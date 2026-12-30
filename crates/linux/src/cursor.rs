//! Optional DriftWM screen-coordinate transport for a single active pointer grab.
//! No request is made outside an explicit drag. Unknown IPC fields are ignored;
//! only the screen coordinates and output connector are retained.
use crate::position::Position;
use serde::Deserialize;
use socket2::{Domain, SockAddr, Socket, Type};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, TryRecvError}};
use std::thread;
use std::time::{Duration, Instant};

const PERIOD:Duration=Duration::from_millis(17); // no more than 59 requests/s
const TIMEOUT:Duration=Duration::from_millis(35);
const MAX_REPLY:usize=1024;
const REQUEST:&[u8]=b"\"Cursor\"\n";

#[derive(Clone,Debug,Deserialize)]
pub struct ScreenCursor {
    pub x:f64,
    pub y:f64,
    pub output:String,
}
#[derive(Deserialize)]
struct CursorReply {
    #[serde(rename="Ok")]
    ok:CursorPayload,
}
#[derive(Deserialize)]
struct CursorPayload {
    #[serde(rename="Cursor")]
    cursor:ScreenCursor,
}
fn decode(line:&[u8])->io::Result<ScreenCursor>{
    let reply:CursorReply=serde_json::from_slice(line).map_err(|_|io::Error::other("unsupported cursor reply"))?;
    let cursor=reply.ok.cursor;
    if !cursor.x.is_finite()||!cursor.y.is_finite()||cursor.x.abs()>1_000_000.||cursor.y.abs()>1_000_000.||cursor.output.is_empty()||cursor.output.len()>128{
        return Err(io::Error::other("invalid cursor reply"));
    }
    Ok(cursor)
}
fn request(stream:&mut UnixStream)->io::Result<ScreenCursor>{
    let deadline=Instant::now()+TIMEOUT;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(REQUEST)?;
    let mut line=Vec::with_capacity(256);
    let mut buf=[0u8;256];
    loop{
        let remaining=deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero(){return Err(io::Error::new(io::ErrorKind::TimedOut,"cursor reply deadline"))}
        stream.set_read_timeout(Some(remaining))?;
        let n=stream.read(&mut buf)?;
        if n==0{return Err(io::Error::new(io::ErrorKind::UnexpectedEof,"cursor socket ended"))}
        if line.len()+n>MAX_REPLY{return Err(io::Error::other("cursor reply too large"))}
        line.extend_from_slice(&buf[..n]);
        if let Some(newline)=line.iter().position(|&b|b==b'\n'){
            if !line[newline+1..].iter().all(|b|b.is_ascii_whitespace()){return Err(io::Error::other("unexpected cursor response"))}
            return decode(&line[..newline]);
        }
    }
}

fn candidate(runtime:&Path,display:&str,explicit:Option<&Path>)->Option<PathBuf>{
    if !runtime.is_absolute() || display.is_empty() || display.len()>64 ||
       !matches!(Path::new(display).components().collect::<Vec<_>>().as_slice(),[Component::Normal(_)]){return None}
    let path=explicit.map(Path::to_path_buf).unwrap_or_else(||runtime.join("driftwm").join(format!("ipc-{display}.sock")));
    if !path.is_absolute() || !path.starts_with(runtime){return None}
    let runtime_real=runtime.canonicalize().ok()?;
    if !path.parent()?.canonicalize().ok()?.starts_with(&runtime_real){return None}
    let user=std::fs::metadata(runtime).ok()?;
    let socket=std::fs::symlink_metadata(&path).ok()?;
    if !user.is_dir()||!socket.file_type().is_socket()||socket.uid()!=user.uid()||socket.mode()&0o077!=0{return None}
    Some(path)
}
pub fn session_socket()->Option<PathBuf>{
    let runtime=PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let display=std::env::var("WAYLAND_DISPLAY").ok()?;
    let explicit=std::env::var_os("DRIFTWM_SOCKET").map(PathBuf::from);
    candidate(&runtime,&display,explicit.as_deref())
}
fn connect(path:&Path)->io::Result<UnixStream>{
    let socket=Socket::new(Domain::UNIX,Type::STREAM,None)?;
    socket.connect_timeout(&SockAddr::unix(path)?,TIMEOUT)?;
    let fd:std::os::fd::OwnedFd=socket.into();
    Ok(UnixStream::from(fd))
}

/// A single worker owns one local socket for the duration of a drag. It cannot
/// accumulate requests or block GTK; the UI drains at most two buffered replies.
pub struct CursorSession{
    stop:Arc<AtomicBool>,
    receive:Receiver<ScreenCursor>,
}
impl CursorSession{
    pub fn start(path:PathBuf)->io::Result<Self>{
        let stop=Arc::new(AtomicBool::new(false));
        let stopped=stop.clone();
        let (send,receive)=mpsc::sync_channel(2);
        thread::Builder::new().name("monsti-drag-cursor".into()).spawn(move||{
            let Ok(mut stream)=connect(&path)else{return};
            while !stopped.load(Ordering::Acquire){
                let before=Instant::now();
                let Ok(cursor)=request(&mut stream)else{break};
                if stopped.load(Ordering::Acquire){break}
                match send.try_send(cursor){
                    Ok(())|Err(mpsc::TrySendError::Full(_))=>{},
                    Err(mpsc::TrySendError::Disconnected(_))=>break,
                }
                let remaining=PERIOD.saturating_sub(before.elapsed());
                if !remaining.is_zero(){thread::sleep(remaining);}
            }
        })?;
        Ok(Self{stop,receive})
    }
    pub fn drain(&self)->(Option<ScreenCursor>,bool){
        let mut latest=None;
        loop{
            match self.receive.try_recv(){
                Ok(sample)=>latest=Some(sample),
                Err(TryRecvError::Empty)=>return (latest,false),
                Err(TryRecvError::Disconnected)=>return (latest,true),
            }
        }
    }
    /// Stop scheduling new requests immediately. An in-flight bounded read
    /// may finish, but no further sample is requested after release.
    pub fn stop(&self){self.stop.store(true,Ordering::Release);}
}
impl Drop for CursorSession{fn drop(&mut self){self.stop();}}

#[derive(Clone,Debug)]
pub struct CursorAnchor{
    origin:Position,
    x:f64,
    y:f64,
    output:String,
}
impl CursorAnchor{
    pub fn new(origin:Position,screen_origin:(i32,i32),grab:(f64,f64),output:String)->Option<Self>{
        if !grab.0.is_finite()||!grab.1.is_finite()||grab.0<0.||grab.1<0.||
            grab.0>crate::position::PET_SIZE as f64||grab.1>crate::position::PET_SIZE as f64||output.is_empty(){return None}
        Some(Self{origin,x:f64::from(screen_origin.0)+f64::from(origin.x)+grab.0,y:f64::from(screen_origin.1)+f64::from(origin.y)+grab.1,output})
    }
    /// Keep a drag on its original monitor; a changed output/invalid reply
    /// fails closed rather than mixing screen and GTK-local coordinate frames.
    pub fn target(&self,sample:&ScreenCursor,width:i32,height:i32)->Option<(Position,f64,f64)>{
        if sample.output!=self.output{return None}
        let dx=sample.x-self.x;let dy=sample.y-self.y;
        Some((self.origin.drag_target(dx,dy,width,height)?,dx,dy))
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    #[test] fn exact_protocol_and_no_canvas_access(){
        let sample=decode(br#"{"Ok":{"Cursor":{"x":463.99,"y":1036.0,"output":"HDMI-A-1","canvas":{"not":"used"}}}}"#).unwrap();
        assert_eq!((sample.x,sample.y,sample.output.as_str()),(463.99,1036.0,"HDMI-A-1"));
        assert!(decode(br#"{"Err":"unsupported"}"#).is_err());
        assert!(decode(br#"{"Ok":{"Cursor":{"x":999999999,"y":1,"output":"a"}}}"#).is_err());
    }
    #[test] fn immutable_absolute_origin_and_output_guard(){
        let anchor=CursorAnchor::new(Position{x:100,y:50},(1920,0),(30.,10.),"HDMI".into()).unwrap();
        let sample=ScreenCursor{x:2110.,y:100.,output:"HDMI".into()};
        let result=anchor.target(&sample,1920,1080).unwrap();
        assert_eq!(result,(Position{x:160,y:90},60.,40.));
        for _ in 0..100{assert_eq!(anchor.target(&sample,1920,1080),Some(result));}
        assert!(anchor.target(&ScreenCursor{output:"other".into(),..sample},1920,1080).is_none());
    }
    #[test] fn fake_socket_only_cursor_bounded_response(){
        use std::io::{BufRead,BufReader};
        let unique=format!("monsti-cursor-test-{}-{:?}",std::process::id(),std::thread::current().id()).replace(['(',')',' '],"");
        let dir=std::env::temp_dir().join(unique);
        std::fs::create_dir(&dir).unwrap();
        let socket=dir.join("cursor.sock");
        let listener=UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket,std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(candidate(&dir,"wayland-1",Some(&socket)),Some(socket.clone()));
        assert!(candidate(&dir,"../unsafe",Some(&socket)).is_none());
        let worker=thread::spawn(move||{
            let(mut server,_)=listener.accept().unwrap();
            let mut line=String::new();
            BufReader::new(&server).read_line(&mut line).unwrap();
            assert_eq!(line,"\"Cursor\"\n");
            server.write_all(b"{\"Ok\":{\"Cursor\":{\"x\":3.5,").unwrap();
            server.write_all(b"\"y\":4,\"output\":\"test\"}}}\n").unwrap();
        });
        let mut client=connect(&socket).unwrap();
        let sample=request(&mut client).unwrap();
        assert_eq!((sample.x,sample.y,sample.output.as_str()),(3.5,4.,"test"));
        worker.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
