use gtk4::{gdk, glib, cairo};
use image::{AnimationDecoder, ImageDecoder, RgbaImage};
use image::codecs::gif::GifDecoder;
use image::imageops::{self, FilterType};
use monsti_core::{PetState, Reaction, Visual};
use std::fs::{self, File};
use std::io::{BufReader, Error, ErrorKind};
use std::path::{Path, PathBuf};

use crate::position::PET_SIZE;
const MAX_INPUT: u64 = 8 * 1024 * 1024;
const MAX_DIM: u32 = 1024;
const MAX_FRAMES: usize = 96;
const SIZE: u32 = PET_SIZE as u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipSpec { pub path: PathBuf, pub once: bool }
fn mood(stage: u8, id: &str, once: bool) -> ClipSpec {
    ClipSpec { path: format!("moods/stage-{}/{id}.gif",stage.clamp(1,5)).into(), once }
}
fn health(stage: u8, id: &str, once: bool) -> ClipSpec {
    ClipSpec { path: format!("health/stage-{}/{id}.gif",stage.clamp(1,5)).into(), once }
}
/// Persistent growth phases are real saved care progress, not animation clocks.
/// A single PNG means no timer and no replay after startup/restore.
fn growth_still(from:u8,step:u8)->ClipSpec{
    let from=from.clamp(1,4);
    ClipSpec{path:format!("growth/growth-{from}-to-{}/step-{}.png",from+1,step.min(2)).into(),once:false}
}
/// Only a qualifying action that actually increments the leaf stage may
/// select the final unfolding clip. It ends on the new healthy plant once.
fn growth_finish(from:u8)->ClipSpec{
    let from=from.clamp(1,4);
    ClipSpec{path:format!("growth/growth-{from}-to-{}/step-3.gif",from+1).into(),once:true}
}
pub fn is_growth_finish(spec:&ClipSpec)->bool{
    spec.once&&(1..=4).any(|from|*spec==growth_finish(from))
}
fn dead() -> ClipSpec { ClipSpec {path:"game-over.png".into(), once:false} }

pub fn base(state: &PetState) -> ClipSpec {
    let stage = state.stage();
    match state.visual() {
        Visual::Healthy => mood(stage,"idle",false),
        Visual::Yellow => health(stage,if state.missed()>=(monsti_core::YELLOW_AT+monsti_core::SHED_AT)/2{"severe"}else{"yellow"},false),
        Visual::Unfolding => growth_still(stage,state.unfold_progress().unwrap_or(0)),
        Visual::GameOver => dead(),
        Visual::Celebration => mood(stage,"idle",false),
    }
}
/// The direction names describe the actual motion, not the wind. The
/// artwork bends opposite to motion, while retaining the exact saved phase.
pub fn drag_clip(state:&PetState,dx:f64,dy:f64)->ClipSpec {
    if !dx.is_finite()||!dy.is_finite()||(dx.abs().max(dy.abs())<0.5){return base(state)}
    let direction=if dx.abs()>=dy.abs(){if dx<0.0{"left"}else{"right"}}else if dy<0.0{"up"}else{"down"};
    let stage=state.stage();
    match state.visual(){
        Visual::Healthy|Visual::Celebration=>ClipSpec{path:format!("drag/stage-{stage}/{direction}.gif").into(),once:false},
        Visual::Unfolding=>ClipSpec{path:format!("drag/growth-{stage}-to-{}/step-{}/{direction}.gif",stage+1,state.unfold_progress().unwrap_or(0)).into(),once:false},
        Visual::Yellow|Visual::GameOver=>base(state),
    }
}
pub fn reaction(state: &PetState, r: Reaction) -> ClipSpec {
    let stage=state.stage();
    if state.is_game_over() { return dead(); }
    if state.is_yellow() && r!=Reaction::Shed { return base(state); }
    // Do not hide a partially grown leaf on inspect, redundant care or an
    // intermediate qualifying milestone. Keep the saved visual phase stable.
    if state.visual()==Visual::Unfolding { return base(state); }
    match r {
        Reaction::Watered => mood(stage,"satisfied",true),
        Reaction::Sunbathed => mood(stage,"happy",true),
        Reaction::Shaded => mood(stage,"rest",true),
        Reaction::Misted => mood(stage,"happy",true),
        Reaction::Petted => mood(stage,"love",true),
        Reaction::Played => mood(stage,"play",true),
        Reaction::Slept => mood(stage,"sleep",true),
        Reaction::Inspected => mood(stage,"curious",true),
        Reaction::NoNeed => mood(stage,"annoyed",true),
        Reaction::Unfolding => base(state),
        Reaction::Grew => growth_finish(stage.saturating_sub(1)),
        Reaction::Recovered => health(stage,"recover",true),
        Reaction::Celebration => mood(stage,"celebrate",true),
        Reaction::Yellowed => health(stage,"yellow",false),
        Reaction::Shed => health(stage.saturating_add(1),"shed",true),
        Reaction::GameOver => dead(),
        Reaction::Restarted => mood(stage,"revived",true),
    }
}
pub fn fallback(state:&PetState)->ClipSpec { mood(state.stage(),"idle",false) }

pub struct Frame {
    pub texture: gdk::MemoryTexture,
    pub delay_ms: u64,
}
pub struct Clip {
    pub spec: ClipSpec,
    pub frames: Vec<Frame>,
    pub input: cairo::Region,
    pub input_cells: usize,
}

fn ioerr(message: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::InvalidData,message.to_string())
}
fn limits() -> image::Limits {
    let mut value=image::Limits::default();
    value.max_image_width=Some(MAX_DIM);value.max_image_height=Some(MAX_DIM);value.max_alloc=Some(16*1024*1024);
    value
}
fn fitted(source: &RgbaImage) -> Result<RgbaImage, Error> {
    let (w,h) = source.dimensions();
    if w==0 || h==0 || w>MAX_DIM || h>MAX_DIM { return Err(ioerr("invalid asset dimensions")); }
    if w==SIZE && h==SIZE { return Ok(source.clone()); }
    let scale = (SIZE as f64 / w as f64).min(SIZE as f64 / h as f64);
    let nw=(w as f64*scale).round().max(1.) as u32;
    let nh=(h as f64*scale).round().max(1.) as u32;
    let scaled=imageops::resize(source,nw,nh,FilterType::Triangle);
    let mut canvas=RgbaImage::new(SIZE,SIZE);
    imageops::replace(&mut canvas,&scaled,((SIZE-nw)/2) as i64,((SIZE-nh)/2) as i64);
    Ok(canvas)
}
fn push_frame(frames: &mut Vec<Frame>, mask: &mut [bool], image: &RgbaImage, delay: u64)->Result<(), Error>{
    if frames.len()>=MAX_FRAMES { return Err(ioerr("too many animation frames")); }
    let fitted=fitted(image)?;
    for (i,p) in fitted.pixels().enumerate(){if p.0[3]>=32 {mask[i]=true;}}
    let bytes=glib::Bytes::from_owned(fitted.into_raw());
    let tex=gdk::MemoryTexture::new(SIZE as i32,SIZE as i32,gdk::MemoryFormat::R8g8b8a8,&bytes,SIZE as usize*4);
    frames.push(Frame{ texture:tex, delay_ms:delay.clamp(34,1000)});
    Ok(())
}
pub fn load(root:&Path,spec:ClipSpec)->Result<Clip,Error>{
    // Paths are selected by internal enums, not by arbitrary user/model text.
    let path=root.join(&spec.path);
    let metadata=fs::metadata(&path)?;
    if !metadata.is_file() || metadata.len()>MAX_INPUT {return Err(ioerr("asset exceeds size limit"))}
    let mut frames=Vec::new();
    let mut mask=vec![false;(SIZE*SIZE) as usize];
    match path.extension().and_then(|v|v.to_str()){
        Some("gif")=>{
            let mut decoder=GifDecoder::new(BufReader::new(File::open(&path)?)).map_err(ioerr)?;
            decoder.set_limits(limits()).map_err(ioerr)?;
            for frame in decoder.into_frames(){
                let frame=frame.map_err(ioerr)?;
                let (n,d)=frame.delay().numer_denom_ms();
                let delay=(n as u64)/(d.max(1) as u64);
                push_frame(&mut frames,&mut mask,frame.buffer(),delay)?;
            }
        }
        Some("png")=>{
            let mut reader=image::ImageReader::open(&path)?;
            reader.limits(limits());
            let buffer=reader.decode().map_err(ioerr)?.to_rgba8();
            push_frame(&mut frames,&mut mask,&buffer,1000)?;
        }
        _=>return Err(ioerr("unsupported animation type")),
    }
    if frames.is_empty(){return Err(ioerr("empty clip"))}
    // Coarse alpha union across the current clip, with a 4px cell size.
    // Outside the sprite's real alpha region the compositor receives clicks.
    let input=cairo::Region::create();
    let mut cells=0;
    for by in (0..SIZE).step_by(4){
        for bx in (0..SIZE).step_by(4){
            let hit=(by..(by+4).min(SIZE)).any(|y|(bx..(bx+4).min(SIZE)).any(|x|mask[(y*SIZE+x) as usize]));
            if hit {
                input.union_rectangle(&cairo::RectangleInt::new(bx as i32,by as i32,4,4)).map_err(ioerr)?;
                cells+=1;
            }
        }
    }
    if cells==0{return Err(ioerr("fully transparent clip"))}
    Ok(Clip{spec,frames,input,input_cells:cells})
}
pub fn next_frame(current:usize,count:usize,once:bool)->Option<usize>{
    if count==0{return None}
    if current+1<count{Some(current+1)}else if once{None}else{Some(0)}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn loop_and_once(){
        assert_eq!(next_frame(0,3,true),Some(1));
        assert_eq!(next_frame(2,3,true),None);
        assert_eq!(next_frame(2,3,false),Some(0));
        assert_eq!(next_frame(0,0,false),None);
    }
    fn care_once(state:&mut PetState)->Reaction {
        use monsti_core::{Action, NEED_DECAY_PERIOD_SECS};
        for _ in 0..=20 {
            for action in [Action::Water,Action::Sun,Action::Shade,Action::Mist,Action::Pet,Action::Play,Action::Sleep] {
                let out=state.perform(action);
                if out.qualifying {return out.reaction}
            }
            state.tick(NEED_DECAY_PERIOD_SECS);
        }
        panic!("no genuine care available");
    }
    #[test] fn stable_growth_phases_and_final_reaction_for_all_stages(){
        let mut state=PetState::new();
        for from in 1..5 {
            for _ in 0..state.growth_target() {care_once(&mut state);}
            for step in 0..=2 {
                let expected=ClipSpec{path:format!("growth/growth-{from}-to-{}/step-{step}.png",from+1).into(),once:false};
                assert_eq!(state.unfold_progress(),Some(step));
                assert_eq!(base(&state),expected);
                assert_eq!(reaction(&state,Reaction::Unfolding),expected);
                assert_eq!(reaction(&state,Reaction::Inspected),expected);
                assert_eq!(reaction(&state,Reaction::NoNeed),expected);
                // Serialization/recovery of a saved phase never emits or
                // guesses a one-shot growth event.
                let restored:PetState=serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
                assert_eq!(base(&restored),expected);
                state=restored;
                let event=care_once(&mut state);
                if step<2 {assert_eq!(event,Reaction::Unfolding);}
                else {
                    assert_eq!(event,Reaction::Grew);
                    let final_clip=reaction(&state,event);
                    assert_eq!(final_clip,ClipSpec{path:format!("growth/growth-{from}-to-{}/step-3.gif",from+1).into(),once:true});
                    assert_eq!(next_frame(23,24,final_clip.once),None);
                    assert_eq!(base(&state),mood(from+1,"idle",false));
                    assert_eq!(base(&state),base(&serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap()));
                }
            }
        }
    }
    #[test] fn drag_selects_real_direction_and_preserves_every_growth_phase(){
        let mut state=PetState::new();
        let dirs=[(-12.,2.,"left"),(12.,1.,"right"),(1.,-12.,"up"),(-1.,12.,"down")];
        for stage in 1..=5 {
            for (dx,dy,id) in dirs {assert_eq!(drag_clip(&state,dx,dy),ClipSpec{path:format!("drag/stage-{stage}/{id}.gif").into(),once:false});}
            assert_eq!(drag_clip(&state,0.,0.),base(&state));
            assert_eq!(drag_clip(&state,f64::NAN,0.),base(&state));
            if stage==5{break}
            for _ in 0..state.growth_target(){care_once(&mut state);}
            for step in 0..=2 {
                let before=serde_json::to_vec(&state).unwrap();
                for (dx,dy,id) in dirs {assert_eq!(drag_clip(&state,dx,dy),ClipSpec{path:format!("drag/growth-{stage}-to-{}/step-{step}/{id}.gif",stage+1).into(),once:false});}
                assert_eq!(serde_json::to_vec(&state).unwrap(),before);
                care_once(&mut state);
            }
        }
    }
    #[test] fn stage_paths_are_bounded(){
        assert_eq!(mood(0,"idle",false).path,PathBuf::from("moods/stage-1/idle.gif"));
        assert_eq!(mood(255,"idle",false).path,PathBuf::from("moods/stage-5/idle.gif"));
    }
}
