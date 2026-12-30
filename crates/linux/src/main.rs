mod animation;
mod position;
mod cursor;
mod idle;

use gtk4::{self as gtk, gdk, gio, glib, prelude::*, Align, Box as GtkBox, Button, Orientation};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use glib::variant::ToVariant;
use monsti_core::{Action, PetState};
use position::{Position, MENU_HEIGHT, MENU_WIDTH, PET_SIZE};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const APP_ID: &str = "org.monsti.Desktop";
const ACTIONS: [(Action,&str,&str);8] = [
    (Action::Water,"water","Water"),
    (Action::Sun,"sun","Sunlight"),
    (Action::Shade,"shade","Shade"),
    (Action::Mist,"mist","Mist"),
    (Action::Pet,"pet","Pet"),
    (Action::Play,"play","Play"),
    (Action::Sleep,"sleep","Rest"),
    (Action::Inspect,"inspect","Inspect needs"),
];
const CSS: &str = "
window.monsti-sprite, window.monsti-menu { background: transparent; }
.monsti-card { background: #24352e; border: 1px solid #718a72; border-radius: 17px; padding: 8px; color: #f3eddd; }
.monsti-card button { background: transparent; border: 0; box-shadow: none; padding: 3px; border-radius: 10px; color: #f3eddd; }
.monsti-card .care { min-width: 46px; min-height: 46px; background: #34493e; }
.monsti-card button:hover, .monsti-card button:focus-visible { background: #496556; }
.monsti-card button:active { background: #64816d; }
.monsti-card progressbar trough { min-height: 5px; background: #17241d; border-radius: 5px; border: 0; }
.monsti-card progressbar progress { min-height: 5px; border: 0; border-radius: 5px; background: #a7d6a5; }
.monsti-card .moisture progress { background: #83b9d1; }
.monsti-card .light progress { background: #e2bd73; }
.monsti-card .energy progress { background: #b6a0d4; }
.monsti-card .mood progress { background: #e3a9aa; }
.monsti-card .warning { color: #ffd3b8; font-size: 11px; }
";

fn icon_button(icon: &str, title: &str) -> Button {
    let button=Button::from_icon_name(icon);
    button.set_tooltip_text(Some(title));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button
}
fn action_icon(root:&Path, id:&str, size:i32) -> gtk::Image {
    let path=root.join("actions").join(format!("{id}.png"));
    // The distributed icons are bounded 64px RGBA PNGs. Use an exact-size
    // texture, rather than a full natural-size image influencing button geometry.
    let texture=(||->Option<gdk::MemoryTexture>{
        if std::fs::metadata(&path).ok()?.len()>128*1024{return None}
        let mut reader=image::ImageReader::open(&path).ok()?;
        let mut limits=image::Limits::default();
        limits.max_image_width=Some(256);limits.max_image_height=Some(256);limits.max_alloc=Some(1024*1024);
        reader.limits(limits);
        let source=reader.decode().ok()?.to_rgba8();
        let image=image::imageops::resize(&source,size as u32,size as u32,image::imageops::FilterType::Triangle);
        let bytes=glib::Bytes::from_owned(image.into_raw());
        Some(gdk::MemoryTexture::new(size,size,gdk::MemoryFormat::R8g8b8a8,&bytes,size as usize*4))
    })();
    match texture { Some(t)=>gtk::Image::from_paintable(Some(&t)),None=>gtk::Image::from_icon_name("image-missing-symbolic") }
}
fn apply_css(){
    if let Some(display)=gdk::Display::default(){
        let css=gtk::CssProvider::new();css.load_from_data(CSS);
        gtk::style_context_add_provider_for_display(&display,&css,gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}
fn primary_monitor()->Option<gdk::Monitor>{
    gdk::Display::default()?.monitors().item(0)?.downcast().ok()
}
fn layer(window:&gtk::ApplicationWindow,name:&str,monitor:Option<&gdk::Monitor>,level:Layer,supported:bool){
    if !supported {return}
    window.init_layer_shell();
    window.set_namespace(Some(name));
    window.set_layer(level);
    window.set_anchor(Edge::Top,true);
    window.set_anchor(Edge::Left,true);
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_monitor(monitor);
}

// A real non-empty GSK texture node is necessary while the gesture surface
// remains mapped: opacity zero or a missing paintable can leave a compositor
// displaying the previous buffer. The alpha=1 sentinel is visually negligible.
fn blank_rgba()->Vec<u8>{
    let mut pixels=vec![0;(PET_SIZE*PET_SIZE*4) as usize];
    pixels[3]=1; pixels
}
fn blank_texture()->gdk::MemoryTexture{
    let bytes=glib::Bytes::from_owned(blank_rgba());
    gdk::MemoryTexture::new(PET_SIZE,PET_SIZE,gdk::MemoryFormat::R8g8b8a8,&bytes,PET_SIZE as usize*4)
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum ArtOwner { Original, Neither, Temporary }
struct DragVisual {
    window:gtk::ApplicationWindow,
    picture:gtk::Picture,
    position:Cell<Position>,
}

struct NativeDrag {
    session:cursor::CursorSession,
    anchor:cursor::CursorAnchor,
    started:Instant,
}

struct IdleMotion {
    plan:idle::IdlePlan,
    started:Instant,
    current:Cell<Position>,
}

fn playback_is_playing(reply:&glib::Variant)->bool{
    if reply.type_().as_str()!="(v)"{return false}
    reply.get::<(glib::Variant,)>().and_then(|(value,)|value.get::<String>()).as_deref()==Some("Playing")
}
/// Only ask existing local MPRIS services about their playback status, never
/// metadata, track names, audio samples, or commands. All calls are bounded
/// and explicitly forbid starting a service.
async fn local_music_playing(connection:gio::DBusConnection)->bool{
    let flags=gio::DBusCallFlags::NO_AUTO_START;
    let Ok(reply)=connection.call_future(Some("org.freedesktop.DBus"),"/org/freedesktop/DBus","org.freedesktop.DBus","ListNames",None,None,flags,300).await else{return false};
    if reply.type_().as_str()!="(as)"{return false}
    let Some((names,))=reply.get::<(Vec<String>,)>()else{return false};
    let parameters=("org.mpris.MediaPlayer2.Player","PlaybackStatus").to_variant();
    for player in names.into_iter().filter(|name|name.starts_with("org.mpris.MediaPlayer2.")).take(4){
        let response=connection.call_future(Some(&player),"/org/mpris/MediaPlayer2","org.freedesktop.DBus.Properties","Get",Some(&parameters),None,flags,300).await;
        if response.as_ref().is_ok_and(playback_is_playing){return true}
    }
    false
}

struct Ui {
    app:gtk::Application,
    sprite:gtk::ApplicationWindow,
    menu:gtk::ApplicationWindow,
    picture:gtk::Picture,
    blank:gdk::MemoryTexture,
    grid:gtk::Grid,
    meters_box:GtkBox,
    meters:Vec<gtk::ProgressBar>,
    restart:Button,
    confirm:GtkBox,
    status:gtk::Label,
    state:RefCell<PetState>,
    state_path:Option<PathBuf>,
    pos_path:Option<PathBuf>,
    assets:PathBuf,
    position:Cell<Position>,
    monitor:Option<gdk::Monitor>,
    layer_supported:bool,
    clip:RefCell<Option<animation::Clip>>,
    frame:Cell<usize>,
    animation_timer:RefCell<Option<glib::SourceId>>,
    tick_timer:RefCell<Option<glib::SourceId>>,
    last_tick:Cell<Instant>,
    last_save:Cell<Instant>,
    drag_origin:Cell<Option<Position>>,
    pending_drag:Cell<Option<Position>>,
    drag_visual:RefCell<Option<DragVisual>>,
    art_owner:Cell<ArtOwner>,
    drag_timer:RefCell<Option<glib::SourceId>>,
    handoff_timer:RefCell<Option<glib::SourceId>>,
    handoff_tick:RefCell<Option<gtk::TickCallbackId>>,
    live_drag_disabled:Cell<bool>,
    native_drag:RefCell<Option<NativeDrag>>,
    native_timer:RefCell<Option<glib::SourceId>>,
    native_latched:Cell<bool>,
    wind_delta:Cell<Option<(f64,f64)>>,
    idle_planner:RefCell<idle::IdlePlanner>,
    idle_motion:RefCell<Option<IdleMotion>>,
    idle_timer:RefCell<Option<glib::SourceId>>,
    music_playing:Cell<bool>,
    music_checked:Cell<Option<Instant>>,
    music_busy:Cell<bool>,
    music_epoch:Cell<u64>,
}

impl Ui {
    fn new(app:&gtk::Application,assets:PathBuf,state:PetState,state_path:Option<PathBuf>,pos_path:Option<PathBuf>,allow_layer:bool)->Rc<Self>{
        let monitor=primary_monitor();
        let (w,h)=monitor.as_ref().map(|m|{let g=m.geometry();(g.width(),g.height())}).unwrap_or((1920,1080));
        let position=pos_path.as_ref().and_then(|p|position::load(p).ok()).unwrap_or_else(||Position::default_for(w,h)).clamped(w,h,PET_SIZE,PET_SIZE);
        let supported=allow_layer && gtk4_layer_shell::is_supported();
        let sprite=gtk::ApplicationWindow::builder().application(app).title("Monsti").decorated(false).resizable(false).default_width(PET_SIZE).default_height(PET_SIZE).hide_on_close(true).build();
        sprite.add_css_class("monsti-sprite");sprite.set_cursor_from_name(Some("default"));
        layer(&sprite,"monsti-pet",monitor.as_ref(),Layer::Overlay,supported);
        // The real interactive sprite is the only layer at rest. Its surface
        // stays stationary during the temporary visual drag handoff.
        let picture=gtk::Picture::new();
        picture.set_can_shrink(true);picture.set_can_target(true);
        picture.set_size_request(PET_SIZE,PET_SIZE);
        picture.set_tooltip_text(Some("Monsti — drag with left mouse; right click for care"));
        sprite.set_child(Some(&picture));
        let menu=gtk::ApplicationWindow::builder().application(app).title("Monsti care").decorated(false).resizable(false).default_width(MENU_WIDTH).hide_on_close(true).build();
        menu.add_css_class("monsti-menu");menu.set_cursor_from_name(Some("default"));
        layer(&menu,"monsti-actions",monitor.as_ref(),Layer::Overlay,supported);
        let card=GtkBox::new(Orientation::Vertical,7);card.add_css_class("monsti-card");
        menu.set_child(Some(&card));
        let grid=gtk::Grid::builder().row_spacing(4).column_spacing(4).column_homogeneous(true).row_homogeneous(true).build();
        let mut action_buttons=Vec::new();
        for (i,(action,id,title)) in ACTIONS.iter().enumerate(){
            let button=Button::new();button.add_css_class("care");
            button.set_child(Some(&action_icon(&assets,id,40)));
            button.set_tooltip_text(Some(title));
            button.update_property(&[gtk::accessible::Property::Label(title)]);
            grid.attach(&button,(i%4) as i32,(i/4) as i32,1,1);
            action_buttons.push((*action,button));
        }
        card.append(&grid);
        let meters_box=GtkBox::new(Orientation::Horizontal,5);
        meters_box.set_homogeneous(true);
        let mut meters=Vec::new();
        for (id,css) in [("water","moisture"),("sun","light"),("sleep","energy"),("pet","mood")]{
            let col=GtkBox::new(Orientation::Vertical,1);
            col.append(&action_icon(&assets,id,20));
            let meter=gtk::ProgressBar::new();meter.add_css_class(css);
            meter.set_hexpand(true);meter.update_property(&[gtk::accessible::Property::Label(css)]);
            col.append(&meter);meters_box.append(&col);meters.push(meter);
        }
        card.append(&meters_box);
        let restart=icon_button("view-refresh-symbolic","Restart Monsti");
        restart.set_halign(Align::Center);restart.add_css_class("care");card.append(&restart);
        let confirm=GtkBox::new(Orientation::Horizontal,5);
        let question=gtk::Label::new(Some("Start over?"));question.set_hexpand(true);confirm.append(&question);
        let cancel=icon_button("window-close-symbolic","Cancel restart");confirm.append(&cancel);
        let reset=icon_button("emblem-ok-symbolic","Confirm restart");confirm.append(&reset);card.append(&confirm);
        let footer=GtkBox::new(Orientation::Horizontal,5);footer.set_halign(Align::End);
        let hide=icon_button("view-hidden-symbolic","Hide Monsti — launch again to show");
        let quit=icon_button("application-exit-symbolic","Quit Monsti");
        let close=icon_button("window-close-symbolic","Close care panel");
        footer.append(&hide);footer.append(&quit);footer.append(&close);card.append(&footer);
        let status=gtk::Label::new(None);status.add_css_class("warning");status.set_wrap(true);status.set_max_width_chars(28);status.set_visible(false);card.append(&status);
        let now=Instant::now();
        // Non-secret PRNG seed, never used for elapsed-care time.
        let seed=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d|d.as_nanos() as u64).unwrap_or(1)^u64::from(std::process::id());
        let this=Rc::new(Self{
            app:app.clone(),sprite,menu,picture,blank:blank_texture(),grid,meters_box,meters,restart,confirm,status,
            state:RefCell::new(state), state_path,pos_path,assets,position:Cell::new(position),monitor,layer_supported:supported,
            clip:RefCell::new(None),frame:Cell::new(0),animation_timer:RefCell::new(None),
            tick_timer:RefCell::new(None),last_tick:Cell::new(now),last_save:Cell::new(now),drag_origin:Cell::new(None),pending_drag:Cell::new(None),drag_visual:RefCell::new(None),art_owner:Cell::new(ArtOwner::Original),drag_timer:RefCell::new(None),handoff_timer:RefCell::new(None),handoff_tick:RefCell::new(None),live_drag_disabled:Cell::new(false),native_drag:RefCell::new(None),native_timer:RefCell::new(None),native_latched:Cell::new(false),wind_delta:Cell::new(None),idle_planner:RefCell::new(idle::IdlePlanner::new(seed)),idle_motion:RefCell::new(None),idle_timer:RefCell::new(None),music_playing:Cell::new(false),music_checked:Cell::new(None),music_busy:Cell::new(false),music_epoch:Cell::new(0),
        });
        for (action,button) in action_buttons{
            let weak=Rc::downgrade(&this);button.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.care(action);});
        }
        let weak=Rc::downgrade(&this);this.restart.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.restart.set_visible(false);ui.confirm.set_visible(true);});
        let weak=Rc::downgrade(&this);cancel.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.update_menu();});
        let weak=Rc::downgrade(&this);reset.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.care(Action::Restart);});
        let weak=Rc::downgrade(&this);hide.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.hide();});
        let weak=Rc::downgrade(&this);quit.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.stop();ui.app.quit();});
        let weak=Rc::downgrade(&this);close.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){ui.menu.set_visible(false);ui.update_menu();});
        let weak=Rc::downgrade(&this);this.sprite.connect_close_request(move |_|{
            if let Some(ui)=weak.upgrade(){ui.hide();}
            glib::Propagation::Stop
        });
        let weak=Rc::downgrade(&this);this.menu.connect_close_request(move |_|{
            if let Some(ui)=weak.upgrade(){ui.menu.set_visible(false);ui.update_menu();}
            glib::Propagation::Stop
        });
        let weak=Rc::downgrade(&this);this.sprite.connect_map(move |_|if let Some(ui)=weak.upgrade(){ui.apply_input();ui.start_active();});
        let weak=Rc::downgrade(&this);this.sprite.connect_unmap(move |_|if let Some(ui)=weak.upgrade(){ui.stop();ui.menu.set_visible(false);});
        let click=gtk::GestureClick::new();click.set_button(gdk::BUTTON_SECONDARY);
        let weak=Rc::downgrade(&this);click.connect_released(move |g,_,_,_|if let Some(ui)=weak.upgrade(){
            if ui.drag_origin.get().is_none(){
                if ui.art_owner.get()!=ArtOwner::Original{ui.cancel_drag();}
                if ui.menu.is_visible(){ui.menu.set_visible(false);ui.update_menu();}else{ui.open_menu();}
            }
            g.set_state(gtk::EventSequenceState::Claimed);
        });
        this.picture.add_controller(click);
        let drag=gtk::GestureDrag::new();drag.set_button(gdk::BUTTON_PRIMARY);
        let weak=Rc::downgrade(&this);drag.connect_drag_begin(move |_,x,y|if let Some(ui)=weak.upgrade(){ui.begin_drag(x,y);});
        let weak=Rc::downgrade(&this);drag.connect_drag_update(move |_,dx,dy|if let Some(ui)=weak.upgrade(){ui.queue_drag(dx,dy);});
        let weak=Rc::downgrade(&this);drag.connect_drag_end(move |_,dx,dy|if let Some(ui)=weak.upgrade(){ui.end_drag(dx,dy);});
        let weak=Rc::downgrade(&this);drag.connect_cancel(move |_,_|if let Some(ui)=weak.upgrade(){ui.cancel_drag();});
        this.picture.add_controller(drag);
        this.update_menu();this.set_position(position);
        this
    }

    fn size(&self)->(i32,i32){
        self.monitor.as_ref().map(|m|{let g=m.geometry();(g.width(),g.height())}).unwrap_or((1920,1080))
    }
    fn set_position(&self,pos:Position){
        let(w,h)=self.size();let p=pos.clamped(w,h,PET_SIZE,PET_SIZE);self.position.set(p);
        if self.layer_supported {self.sprite.set_margin(Edge::Left,p.x);self.sprite.set_margin(Edge::Top,p.y);}
    }
    fn begin_drag(self:&Rc<Self>,x:f64,y:f64){
        self.cancel_idle(true);
        self.cancel_drag();
        if !self.layer_supported {return}
        self.drag_origin.set(Some(self.position.get()));
        self.live_drag_disabled.set(false);self.wind_delta.set(Some((0.,0.)));
        self.menu.set_visible(false);
        if self.sprite.is_mapped(){self.start_native_drag(x,y);}
    }
    fn start_native_drag(self:&Rc<Self>,x:f64,y:f64){
        let Some(path)=cursor::session_socket()else{return};
        let Some(monitor)=self.monitor.as_ref()else{return};
        let Some(output)=monitor.connector()else{return};
        let geometry=monitor.geometry();
        let Some(origin)=self.drag_origin.get()else{return};
        let Some(anchor)=cursor::CursorAnchor::new(origin,(geometry.x(),geometry.y()),(x,y),output.to_string())else{return};
        let Ok(session)=cursor::CursorSession::start(path)else{return};
        *self.native_drag.borrow_mut()=Some(NativeDrag{session,anchor,started:Instant::now()});
        let weak=Rc::downgrade(self);
        *self.native_timer.borrow_mut()=Some(glib::timeout_add_local(Duration::from_millis(17),move ||{
            let Some(ui)=weak.upgrade()else{return glib::ControlFlow::Break};
            if ui.poll_native_drag(){glib::ControlFlow::Continue}
            else{ui.native_timer.borrow_mut().take();glib::ControlFlow::Break}
        }));
    }
    fn poll_native_drag(self:&Rc<Self>)->bool{
        if self.drag_origin.get().is_none(){self.native_drag.borrow_mut().take();return false}
        let (sample,ended,expired,anchor)={
            let native=self.native_drag.borrow();
            let Some(native)=native.as_ref()else{return false};
            let(sample,ended)=native.session.drain();
            (sample,ended,native.started.elapsed()>Duration::from_millis(120),native.anchor.clone())
        };
        let mut valid=false;
        if let Some(sample)=sample.as_ref(){
            let(w,h)=self.size();
            if let Some((target,dx,dy))=anchor.target(sample,w,h){
                self.native_latched.set(true);valid=true;
                if target!=self.position.get(){self.set_position(target);}
                self.update_wind(dx,dy);
            }
        }
        let failed=ended||(sample.is_some()&&!valid)||(!self.native_latched.get()&&expired);
        if failed{
            self.native_drag.borrow_mut().take();
            if !self.native_latched.get(){
                // No native sample was ever accepted, so the real surface is
                // still stationary. The existing portable path is safe here.
                self.move_drag_visual();
            }
            // Once native movement engaged, freeze the most recent absolute
            // position through release. Never mix in GTK-local offsets.
            return false
        }
        true
    }
    fn finish_native_drag(&self)->bool{
        if let Some(timer)=self.native_timer.borrow_mut().take(){timer.remove();}
        let native=self.native_drag.borrow_mut().take();
        if let Some(native)=native{
            native.session.stop();
            // Drain only already available replies from the active grab; no
            // fresh cursor request is made after button release.
            let(sample,_)=native.session.drain();
            if let Some(sample)=sample{
                let(w,h)=self.size();
                if let Some((target,_,_))=native.anchor.target(&sample,w,h){
                    self.native_latched.set(true);
                    if target!=self.position.get(){self.set_position(target);}
                }
            }
        }
        self.native_latched.replace(false)
    }
    fn cancel_native_drag(&self){
        if let Some(timer)=self.native_timer.borrow_mut().take(){timer.remove();}
        self.native_drag.borrow_mut().take();
        if self.native_latched.replace(false){
            if let Some(origin)=self.drag_origin.get(){self.set_position(origin);}
        }
    }
    fn update_wind(self:&Rc<Self>,dx:f64,dy:f64){
        let(x,y)=self.wind_delta.get().unwrap_or((0.,0.));
        let(mx,my)=(dx-x,dy-y);
        if !mx.is_finite()||!my.is_finite()||mx.abs().max(my.abs())<2.{return}
        self.wind_delta.set(Some((dx,dy)));
        // A final growth reveal must finish exactly once; a drag may not
        // replace it, restart it or advance core care state.
        let final_growth=self.clip.borrow().as_ref().is_some_and(|clip|clip.spec.once&&clip.spec.path.extension().is_some_and(|v|v=="gif")&&clip.spec.path.starts_with("growth")&&clip.spec.path.file_name().is_some_and(|v|v=="step-3.gif"));
        if final_growth{return}
        let spec=animation::drag_clip(&self.state.borrow(),mx,my);
        if spec.path.starts_with("drag"){
            self.set_clip(spec,false);
        }
    }
    fn end_wind(self:&Rc<Self>){
        self.wind_delta.set(None);
        let wind=self.clip.borrow().as_ref().is_some_and(|clip|clip.spec.path.starts_with("drag"));
        if wind{self.set_base();}
    }
    fn queue_drag(self:&Rc<Self>,dx:f64,dy:f64){
        let Some(origin)=self.drag_origin.get()else{return};
        if !self.layer_supported || self.native_latched.get(){return}
        let(w,h)=self.size();
        self.pending_drag.set(origin.drag_target(dx,dy,w,h));
        self.update_wind(dx,dy);
        // Initial native query is asynchronous. Do not map the portable
        // visual while that decision is pending.
        if self.native_drag.borrow().is_some() || !self.sprite.is_mapped() || self.live_drag_disabled.get(){return}
        if self.drag_timer.borrow().is_some(){return}
        let weak=Rc::downgrade(self);
        *self.drag_timer.borrow_mut()=Some(glib::timeout_add_local_once(Duration::from_millis(16),move ||{
            if let Some(ui)=weak.upgrade(){ui.drag_timer.borrow_mut().take();ui.move_drag_visual();}
        }));
    }

    /// Construct but do not map the temporary visual. It is blank to begin
    /// with, has no input region or keyboard, and is destroyed on release.
    fn create_drag_visual(self:&Rc<Self>,target:Position){
        if self.drag_visual.borrow().is_some(){return}
        let window=gtk::ApplicationWindow::builder().application(&self.app).title("Monsti").decorated(false).resizable(false).default_width(PET_SIZE).default_height(PET_SIZE).build();
        window.add_css_class("monsti-sprite");window.set_focusable(false);
        // Keep the real interactive Overlay above this temporary Top layer.
        layer(&window,"monsti-drag",self.monitor.as_ref(),Layer::Top,self.layer_supported);
        if self.layer_supported{window.set_margin(Edge::Left,target.x);window.set_margin(Edge::Top,target.y);}
        let picture=gtk::Picture::new();picture.set_can_shrink(true);picture.set_can_target(false);
        picture.set_size_request(PET_SIZE,PET_SIZE);picture.set_paintable(Some(&self.blank));window.set_child(Some(&picture));
        window.connect_realize(|w|if let Some(surface)=w.surface(){surface.set_input_region(&gtk::cairo::Region::create());});
        let weak=Rc::downgrade(self);window.connect_map(move |w|{
            if let Some(surface)=w.surface(){surface.set_input_region(&gtk::cairo::Region::create());}
            if let Some(ui)=weak.upgrade(){ui.start_visual_handoff();}
        });
        let weak=Rc::downgrade(self);window.connect_unmap(move |_|{
            if let Some(ui)=weak.upgrade(){
                if ui.drag_origin.get().is_some() && ui.drag_visual.borrow().is_some(){ui.fallback_live();}
            }
        });
        let weak=Rc::downgrade(self);window.connect_close_request(move |_|{
            if let Some(ui)=weak.upgrade(){ui.cancel_drag();}
            glib::Propagation::Stop
        });
        *self.drag_visual.borrow_mut()=Some(DragVisual{window,picture,position:Cell::new(target)});
    }
    fn move_drag_visual(self:&Rc<Self>){
        let Some(target)=self.pending_drag.get()else{return};
        let Some(origin)=self.drag_origin.get()else{return};
        if !self.layer_supported || !self.sprite.is_mapped() || self.live_drag_disabled.get() || self.native_drag.borrow().is_some() || self.native_latched.get(){return}
        if self.drag_visual.borrow().is_none(){
            if target==origin{return}
            self.create_drag_visual(target);
            let window=self.drag_visual.borrow().as_ref().map(|visual|visual.window.clone());
            if let Some(window)=window{window.set_visible(true);}
        }else if let Some(visual)=self.drag_visual.borrow().as_ref(){
            if visual.position.get()!=target{
                visual.window.set_margin(Edge::Left,target.x);
                visual.window.set_margin(Edge::Top,target.y);
                visual.position.set(target);
            }
        }
    }
    fn current_texture(&self)->Option<gdk::MemoryTexture>{
        self.clip.borrow().as_ref()?.frames.get(self.frame.get()).map(|frame|frame.texture.clone())
    }
    fn clear_picture(&self,picture:&gtk::Picture){
        picture.set_opacity(1.);
        picture.set_paintable(Some(&self.blank));
        picture.queue_draw();
    }
    fn picture_is_blank(&self,picture:&gtk::Picture)->bool{
        let blank:gdk::Paintable=self.blank.clone().upcast();
        picture.paintable().is_some_and(|paintable|paintable==blank)
    }
    /// At most one picture owns visible artwork. Never leave a missing
    /// paintable or opacity-zero node on a mapped drag surface: commit an
    /// actual almost-transparent full-size texture instead.
    fn switch_art(&self,owner:ArtOwner){
        self.clear_picture(&self.picture);
        if let Some(visual)=self.drag_visual.borrow().as_ref(){self.clear_picture(&visual.picture);}
        self.art_owner.set(owner);
        if let Some(texture)=self.current_texture(){self.paint(&texture);}
    }
    fn start_visual_handoff(self:&Rc<Self>){
        if self.drag_origin.get().is_none() || self.drag_visual.borrow().is_none() || self.live_drag_disabled.get(){return}
        if self.art_owner.get()!=ArtOwner::Original{return}
        self.switch_art(ArtOwner::Neither);
        if let Some(timer)=self.handoff_timer.borrow_mut().take(){timer.remove();}
        if let Some(tick)=self.handoff_tick.borrow_mut().take(){tick.remove();}
        // Wait for two full GTK paint cycles before transferring artwork to the
        // blank temporary layer. A timer alone does not establish a buffer
        // redraw. Queue explicit drawing on both intervening frame ticks.
        let ticks=Cell::new(0);
        let weak=Rc::downgrade(self);
        *self.handoff_tick.borrow_mut()=Some(self.picture.add_tick_callback(move |picture,_|{
            let Some(ui)=weak.upgrade()else{return glib::ControlFlow::Break};
            let count=ticks.get()+1;ticks.set(count);
            if count<3{picture.queue_draw();return glib::ControlFlow::Continue}
            // Returning Break owns removal of this callback, not clear_drag_timers.
            ui.handoff_tick.borrow_mut().take();
            if let Some(timer)=ui.handoff_timer.borrow_mut().take(){timer.remove();}
            let mapped=ui.drag_visual.borrow().as_ref().is_some_and(|v|v.window.is_mapped());
            if ui.drag_origin.get().is_some()&&mapped{ui.switch_art(ArtOwner::Temporary);}
            else{ui.fallback_live();}
            glib::ControlFlow::Break
        }));
        // If a compositor stops providing frame clocks, never show two
        // sprites. Fall back to the tested release-only interaction for this
        // physical grab; the original drag origin is preserved.
        let weak=Rc::downgrade(self);
        *self.handoff_timer.borrow_mut()=Some(glib::timeout_add_local_once(Duration::from_millis(250),move ||{
            if let Some(ui)=weak.upgrade(){ui.handoff_timer.borrow_mut().take();ui.fallback_live();}
        }));
    }
    fn discard_drag_visual(&self){
        let visual=self.drag_visual.borrow_mut().take();
        if let Some(visual)=visual{
            self.clear_picture(&visual.picture);
            visual.window.set_visible(false);visual.window.destroy();
        }
    }
    fn clear_drag_timers(&self){
        if let Some(timer)=self.drag_timer.borrow_mut().take(){timer.remove();}
        if let Some(timer)=self.handoff_timer.borrow_mut().take(){timer.remove();}
        if let Some(tick)=self.handoff_tick.borrow_mut().take(){tick.remove();}
    }
    fn fallback_live(&self){
        self.clear_drag_timers();self.live_drag_disabled.set(true);
        self.switch_art(ArtOwner::Neither);
        self.discard_drag_visual();
        self.switch_art(ArtOwner::Original);
    }
    fn end_drag(self:&Rc<Self>,dx:f64,dy:f64){
        let native=self.finish_native_drag();
        self.clear_drag_timers();self.pending_drag.set(None);self.live_drag_disabled.set(false);
        let Some(origin)=self.drag_origin.take()else{self.end_wind();return};
        if native{
            if self.position.get()!=origin{self.persist_position();}
            self.end_wind();return
        }
        let(w,h)=self.size();
        let target=origin.drag_target(dx,dy,w,h).unwrap_or(origin);
        let switched=self.art_owner.get()!=ArtOwner::Original;
        if switched{self.switch_art(ArtOwner::Neither);}
        self.discard_drag_visual();
        // The original still owns the same input grab coordinate frame until
        // release. Commit its final native position exactly once.
        if target!=origin{self.set_position(target);self.persist_position();}
        if switched && self.sprite.is_mapped(){
            // The temporary image is already blank and gone. Allow the
            // compositor one short frame to apply the actual final margins.
            let weak=Rc::downgrade(self);
            *self.handoff_timer.borrow_mut()=Some(glib::timeout_add_local_once(Duration::from_millis(18),move ||{
                if let Some(ui)=weak.upgrade(){ui.handoff_timer.borrow_mut().take();ui.switch_art(ArtOwner::Original);}
            }));
        }else{self.switch_art(ArtOwner::Original);}
        self.end_wind();
    }
    fn cancel_drag(self:&Rc<Self>){
        self.cancel_native_drag();self.clear_drag_timers();self.pending_drag.set(None);self.drag_origin.set(None);self.live_drag_disabled.set(false);
        let switched=self.art_owner.get()!=ArtOwner::Original;
        if switched{self.switch_art(ArtOwner::Neither);}
        self.discard_drag_visual();
        if switched{self.switch_art(ArtOwner::Original);}
        self.end_wind();
    }
    fn paint(&self,texture:&gdk::MemoryTexture){
        match self.art_owner.get(){
            ArtOwner::Original=>self.picture.set_paintable(Some(texture)),
            ArtOwner::Neither=>{},
            ArtOwner::Temporary=>if let Some(visual)=self.drag_visual.borrow().as_ref(){visual.picture.set_paintable(Some(texture));},
        }
    }
    fn open_menu(self:&Rc<Self>){
        self.cancel_idle(false);
        self.update_menu();
        let(w,h)=self.size();let p=self.position.get().menu(w,h);
        if self.layer_supported {self.menu.set_margin(Edge::Left,p.x);self.menu.set_margin(Edge::Top,p.y);}
        self.menu.present();
    }
    fn update_menu(&self){
        let state=self.state.borrow();
        let n=state.needs();
        for (meter,(label,value)) in self.meters.iter().zip([("Moisture",n.moisture),("Light",n.light),("Energy",n.energy),("Mood",n.mood)]){
            let text=format!("{label}: {value}%");
            meter.set_fraction(f64::from(value)/100.);
            meter.set_tooltip_text(Some(&text));
            meter.update_property(&[gtk::accessible::Property::Label(&text)]);
        }
        let game_over=state.is_game_over();
        self.grid.set_visible(!game_over);self.meters_box.set_visible(!game_over);
        self.restart.set_visible(game_over);self.confirm.set_visible(false);
    }
    fn report_error(&self,message:&str){
        self.status.set_text(message);self.status.set_visible(true);eprintln!("{message}");
    }
    fn persist_state(&self){
        if let Some(path)=&self.state_path{
            if let Err(e)=self.state.borrow().save(path){self.report_error(&format!("Could not save Monsti: {e}"));}
        }
        self.last_save.set(Instant::now());
    }
    fn persist_position(&self){
        if let Some(path)=&self.pos_path{
            if let Err(e)=position::save(path,self.position.get()){self.report_error(&format!("Could not save position: {e}"));}
        }
    }
    fn stop_animation(&self){
        if let Some(timer)=self.animation_timer.borrow_mut().take(){timer.remove();}
    }
    fn apply_input(&self){
        if self.layer_supported{
            if let(Some(surface),Some(clip))=(self.sprite.surface(),self.clip.borrow().as_ref()){
                surface.set_input_region(&clip.input);
            }
        }
    }
    fn set_clip(self:&Rc<Self>,spec:animation::ClipSpec,force:bool){
        if !force && self.clip.borrow().as_ref().is_some_and(|c|c.spec==spec){return}
        self.stop_animation();
        {
            let mut active=self.clip.borrow_mut();
            if let Some(clip)=active.as_mut(){
                if clip.spec.path==spec.path{
                    clip.spec=spec.clone();
                    self.frame.set(0);self.paint(&clip.frames[0].texture);
                    drop(active);
                    if self.sprite.is_mapped(){self.schedule_frame();}
                    return;
                }
            }
        }
        let spec_path=spec.path.clone();
        let result=animation::load(&self.assets,spec).or_else(|e|{
            eprintln!("Could not load {}: {e}",spec_path.display());
            let fallback=animation::fallback(&self.state.borrow());
            animation::load(&self.assets,fallback)
        });
        match result{
            Ok(clip)=>{
                self.paint(&clip.frames[0].texture);
                self.frame.set(0);*self.clip.borrow_mut()=Some(clip);
                self.apply_input();
                if self.sprite.is_mapped(){self.schedule_frame();}
            }
            Err(e)=>self.report_error(&format!("Monsti artwork unavailable: {e}")),
        }
    }
    fn set_base(self:&Rc<Self>){
        let spec=animation::base(&self.state.borrow());
        self.set_clip(spec,false);
    }
    fn schedule_frame(self:&Rc<Self>){
        self.stop_animation();
        let delay={
            let c=self.clip.borrow();
            let Some(clip)=c.as_ref() else{return};
            if (clip.frames.len()<2 && !clip.spec.once) || !self.sprite.is_mapped(){return}
            clip.frames[self.frame.get()].delay_ms
        };
        let weak=Rc::downgrade(self);
        *self.animation_timer.borrow_mut()=Some(glib::timeout_add_local_once(Duration::from_millis(delay),move ||{
            let Some(ui)=weak.upgrade() else{return};
            ui.animation_timer.borrow_mut().take();
            if !ui.sprite.is_mapped(){return}
            ui.advance_frame();
        }));
    }
    fn advance_frame(self:&Rc<Self>){
        let next={
            let c=self.clip.borrow();
            let Some(clip)=c.as_ref() else{return};
            animation::next_frame(self.frame.get(),clip.frames.len(),clip.spec.once)
        };
        if let Some(index)=next{
            if let Some(clip)=self.clip.borrow().as_ref(){self.paint(&clip.frames[index].texture);}
            self.frame.set(index);
            if self.sprite.is_mapped(){self.schedule_frame();}
        }else{self.set_base();}
    }
    fn idle_eligible(&self)->bool{
        if !self.layer_supported || !self.sprite.is_mapped() || self.menu.is_visible() ||
            self.drag_origin.get().is_some() || self.art_owner.get()!=ArtOwner::Original{return false}
        let state=self.state.borrow();
        if !matches!(state.visual(),monsti_core::Visual::Healthy|monsti_core::Visual::Celebration){return false}
        let clip=self.clip.borrow();
        let Some(clip)=clip.as_ref()else{return false};
        !clip.spec.once && (self.idle_motion.borrow().is_some() ||
            clip.spec.path.file_name().is_some_and(|name|name=="idle.gif"))
    }
    fn clear_music_hint(&self){
        if self.music_busy.get()||self.music_checked.get().is_some()||self.music_playing.get(){
            self.music_epoch.set(self.music_epoch.get().wrapping_add(1));
            self.music_busy.set(false);self.music_checked.set(None);self.music_playing.set(false);
        }
    }
    fn probe_music(self:&Rc<Self>){
        if self.music_busy.get() || self.music_checked.get().is_some_and(|at|at.elapsed()<Duration::from_millis(900)){return}
        let Some(connection)=self.app.dbus_connection()else{return};
        let generation=self.music_epoch.get();self.music_busy.set(true);
        let weak=Rc::downgrade(self);
        glib::spawn_future_local(async move{
            let playing=local_music_playing(connection).await;
            let Some(ui)=weak.upgrade()else{return};
            if ui.music_epoch.get()!=generation{return}
            ui.music_busy.set(false);
            if !ui.idle_eligible(){ui.clear_music_hint();return}
            ui.music_playing.set(playing);ui.music_checked.set(Some(Instant::now()));
            let dancing=ui.idle_motion.borrow().as_ref().is_some_and(|motion|motion.plan.kind==idle::IdleKind::Dance);
            if dancing&&!playing{ui.cancel_idle(false);}
        });
    }
    fn music_fresh(&self)->bool{
        self.music_playing.get() && self.music_checked.get().is_some_and(|at|at.elapsed()<=Duration::from_millis(2500))
    }
    fn poll_idle(self:&Rc<Self>,elapsed_ms:u64){
        let(w,h)=self.size();
        let Some(bounds)=idle::Bounds::for_output(w,h,PET_SIZE,PET_SIZE)else{self.cancel_idle(false);return};
        let eligible=self.idle_eligible();
        if eligible{
            let due={let planner=self.idle_planner.borrow();!planner.is_active()&&planner.remaining_ms()<=3000};
            let dancing=self.idle_motion.borrow().as_ref().is_some_and(|motion|motion.plan.kind==idle::IdleKind::Dance);
            if due||dancing{self.probe_music();}
        }else{self.clear_music_hint();}
        let pos=self.position.get();
        let event=self.idle_planner.borrow_mut().poll(elapsed_ms,eligible,self.music_fresh(),idle::Point{x:pos.x,y:pos.y},bounds);
        match event{
            idle::IdleEvent::None=>{},
            idle::IdleEvent::Started(plan)=>self.start_idle(plan),
            idle::IdleEvent::Cancelled(_)=>self.cancel_idle(false),
        }
    }
    fn start_idle(self:&Rc<Self>,plan:idle::IdlePlan){
        let pos=Position{x:plan.origin.x,y:plan.origin.y};
        *self.idle_motion.borrow_mut()=Some(IdleMotion{plan,started:Instant::now(),current:Cell::new(pos)});
        let name=match plan.kind{idle::IdleKind::Hop=>"happy",idle::IdleKind::Wander=>"curious",idle::IdleKind::Dance=>"play"};
        let stage=self.state.borrow().stage();
        self.set_clip(animation::ClipSpec{path:format!("moods/stage-{stage}/{name}.gif").into(),once:false},false);
        if !self.sprite.is_mapped(){return}
        let weak=Rc::downgrade(self);
        *self.idle_timer.borrow_mut()=Some(glib::timeout_add_local(Duration::from_millis(33),move ||{
            let Some(ui)=weak.upgrade()else{return glib::ControlFlow::Break};
            if !ui.idle_eligible(){
                ui.idle_timer.borrow_mut().take();ui.cancel_idle(false);
                return glib::ControlFlow::Break
            }
            let elapsed=ui.idle_motion.borrow().as_ref().map(|motion|motion.started.elapsed().as_millis() as u64);
            if elapsed.is_some_and(|ms|ui.step_idle(ms)){glib::ControlFlow::Continue}
            else{ui.idle_timer.borrow_mut().take();glib::ControlFlow::Break}
        }));
    }
    /// Programmatic idle motion adjusts only the current existing layer's
    /// visual margins. Committed user position changes once on completion.
    fn step_idle(self:&Rc<Self>,elapsed_ms:u64)->bool{
        let frame={
            let motion=self.idle_motion.borrow();
            let Some(motion)=motion.as_ref()else{return false};
            let frame=motion.plan.sample(elapsed_ms);
            let p=Position{x:frame.position.x,y:frame.position.y};
            if motion.current.replace(p)!=p&&self.layer_supported{
                self.sprite.set_margin(Edge::Left,p.x);self.sprite.set_margin(Edge::Top,p.y);
            }
            frame
        };
        if !frame.finished{return true}
        self.idle_motion.borrow_mut().take();
        if let Some(point)=self.idle_planner.borrow_mut().complete(){
            let dest=Position{x:point.x,y:point.y};let previous=self.position.get();
            self.set_position(dest);
            if dest!=previous{self.persist_position();}
        }
        self.set_base();false
    }
    fn cancel_idle(self:&Rc<Self>,freeze_for_drag:bool){
        if let Some(timer)=self.idle_timer.borrow_mut().take(){timer.remove();}
        let motion=self.idle_motion.borrow_mut().take();
        let origin=self.idle_planner.borrow_mut().cancel();
        self.clear_music_hint();
        if let Some(motion)=motion{
            let p=if freeze_for_drag{
                // If a real press catches a bouncing plant, freeze its visible
                // position rather than move the gesture surface under the grab.
                motion.current.get()
            }else{
                let p=origin.unwrap_or(motion.plan.origin);Position{x:p.x,y:p.y}
            };
            let previous=self.position.get();
            self.set_position(p);if freeze_for_drag&&p!=previous{self.persist_position();}
            self.set_base();
        }
    }
    fn care(self:&Rc<Self>,action:Action){
        self.cancel_idle(false);
        let result=self.state.borrow_mut().perform(action);
        self.picture.set_tooltip_text(Some(result.message));
        self.update_menu();
        let spec=animation::reaction(&self.state.borrow(),result.reaction);
        // Keep the already triggered final leaf animation intact through
        // subsequent clicks; they still update care and persist normally.
        // Another Grew event can select its own transition, never replay the old one.
        let finishing=self.clip.borrow().as_ref().is_some_and(|c|animation::is_growth_finish(&c.spec));
        if !finishing || result.reaction==monsti_core::Reaction::Grew {self.set_clip(spec,true);}
        if result.changed{self.persist_state();}
        if !self.state.borrow().is_game_over(){self.start_tick();}
    }
    fn start_tick(self:&Rc<Self>){
        if self.tick_timer.borrow().is_some() || self.state.borrow().is_game_over() || !self.sprite.is_mapped(){return}
        self.last_tick.set(Instant::now());
        let weak=Rc::downgrade(self);
        *self.tick_timer.borrow_mut()=Some(glib::timeout_add_seconds_local(1,move ||{
            let Some(ui)=weak.upgrade() else{return glib::ControlFlow::Break};
            if !ui.sprite.is_mapped(){ui.tick_timer.borrow_mut().take();return glib::ControlFlow::Break}
            let now=Instant::now();let elapsed=now.duration_since(ui.last_tick.get()).as_secs();
            if elapsed==0{return glib::ControlFlow::Continue}
            // No catch-up after suspend or an unresponsive desktop. Preserve
            // subsecond remainder for normal one-second scheduling jitter.
            ui.last_tick.set(if elapsed>3{now}else{ui.last_tick.get()+Duration::from_secs(elapsed)});
            let event=ui.state.borrow_mut().tick(elapsed.min(2));
            if let Some(r)=event.reaction{
                ui.cancel_idle(false);
                let spec=animation::reaction(&ui.state.borrow(),r);
                ui.set_clip(spec,true);
            }
            if event.changed{
                ui.update_menu();
                if event.reaction.is_none() && ui.idle_motion.borrow().is_none() && ui.drag_origin.get().is_none() && !ui.clip.borrow().as_ref().is_some_and(|c|c.spec.once) {ui.set_base();}
            }
            ui.poll_idle(elapsed.saturating_mul(1000));
            if event.reaction.is_some() || now.duration_since(ui.last_save.get())>=Duration::from_secs(60){ui.persist_state();}
            if ui.state.borrow().is_game_over(){ui.tick_timer.borrow_mut().take();glib::ControlFlow::Break}else{glib::ControlFlow::Continue}
        }));
    }
    fn start_active(self:&Rc<Self>){
        self.set_base();
        self.schedule_frame();
        self.start_tick();
    }
    fn stop(self:&Rc<Self>){
        self.cancel_idle(false);
        self.stop_animation();
        if let Some(timer)=self.tick_timer.borrow_mut().take(){timer.remove();}
        self.cancel_drag();
        self.stop_animation();
        self.persist_state();self.persist_position();
    }
    fn hide(self:&Rc<Self>){
        let mapped=self.sprite.is_mapped();
        self.menu.set_visible(false);self.sprite.set_visible(false);
        if !mapped {self.stop();}
        self.clip.borrow_mut().take();self.picture.set_paintable(None::<&gdk::Paintable>);
        // Keep only the existing event-loop instance; no idle ticking or decode.
        // Re-running the app activates the held application window again.
    }
    fn show(self:&Rc<Self>){
        if !self.sprite.is_visible(){
            self.set_base();self.sprite.present();
        }
    }
}

fn asset_dir(explicit:Option<PathBuf>)->Option<PathBuf>{
    let valid=|p:&Path|p.join("moods/stage-1/idle.gif").is_file()&&p.join("actions/water.png").is_file();
    if let Some(path)=explicit {return valid(&path).then_some(path)}
    let mut candidates=Vec::new();
    if let Some(p)=std::env::var_os("MONSTI_ASSET_DIR"){candidates.push(PathBuf::from(p));}
    if let Some(p)=std::env::var_os("XDG_DATA_HOME"){candidates.push(PathBuf::from(p).join("monsti/assets"));}
    else if let Some(h)=std::env::var_os("HOME"){candidates.push(PathBuf::from(h).join(".local/share/monsti/assets"));}
    candidates.push(PathBuf::from("/usr/local/share/monsti/assets"));
    candidates.push(PathBuf::from("/usr/share/monsti/assets"));
    candidates.push(PathBuf::from("assets")); // cargo run from checkout
    candidates.into_iter().find(|p|valid(p))
}

// Exercise the exact frame advancement routine at each decoded frame delay;
// the fixture stays unmapped, so no real desktop surface is exposed.
fn smoke_play(ui:&Rc<Ui>,steps:usize){
    for _ in 0..steps{
        let delay=ui.clip.borrow().as_ref().expect("active frame").frames[ui.frame.get()].delay_ms;
        let ev=glib::MainLoop::new(None,false);let done=ev.clone();let ui=ui.clone();
        glib::timeout_add_local_once(Duration::from_millis(delay),move ||{ui.advance_frame();done.quit();});
        ev.run();
    }
}

fn smoke(assets:PathBuf)->Result<(),Box<dyn std::error::Error>>{
    gtk::init()?;apply_css();
    let app=gtk::Application::builder().application_id("org.monsti.Test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.register(gio::Cancellable::NONE)?;
    let ui=Ui::new(&app,assets.clone(),PetState::new(),None,None,true);
    assert!(!ui.sprite.is_mapped()&&!ui.menu.is_mapped());
    assert_eq!(ACTIONS.len(),8);
    assert!(ui.grid.child_at(3,1).is_some());
    if ui.layer_supported{
        assert_eq!(ui.sprite.keyboard_mode(),KeyboardMode::None);
        assert_eq!(ui.menu.keyboard_mode(),KeyboardMode::None);
        assert_eq!(ui.sprite.layer(),Layer::Overlay);
        assert_eq!(ui.menu.layer(),Layer::Overlay);
        assert!(ui.picture.can_target());
        let original=ui.position.get();
        let(w,h)=ui.size();
        let dx=if original.x>40{-40.}else{40.};
        let dy=if original.y>20{-20.}else{20.};
        let target=original.drag_target(dx,dy,w,h).unwrap();
        ui.begin_drag(0.,0.);
        for _ in 0..10 {ui.queue_drag(dx,dy);}
        assert_eq!(ui.pending_drag.get(),Some(target));
        assert_eq!(ui.position.get(),original);
        assert_eq!(ui.sprite.margin(Edge::Left),original.x);
        assert_eq!(ui.sprite.margin(Edge::Top),original.y);
        ui.end_drag(dx,dy);
        assert_eq!(ui.position.get(),target);
        assert_eq!(ui.sprite.margin(Edge::Left),target.x);
        assert_eq!(ui.sprite.margin(Edge::Top),target.y);
        assert!(ui.pending_drag.get().is_none());
        ui.begin_drag(0.,0.);ui.end_drag(0.,0.);
        assert_eq!(ui.position.get(),target);
        ui.begin_drag(0.,0.);ui.queue_drag(-15.,10.);ui.cancel_drag();
        assert_eq!(ui.position.get(),target);
        assert_eq!(ui.sprite.margin(Edge::Left),target.x);
        assert!(ui.pending_drag.get().is_none());
        assert_eq!(ui.app.windows().len(),2,"only sprite and care menu exist");
    }
    ui.set_base();
    // Actual native picture ownership: at rest only the real sprite has
    // pixels; an unmapped blank temporary layer takes over only after clear.
    if ui.layer_supported{
        assert!(ui.picture.paintable().is_some());
        let target=ui.position.get();
        ui.create_drag_visual(target);
        {
            let visual=ui.drag_visual.borrow();let visual=visual.as_ref().unwrap();
            assert_eq!(visual.window.layer(),Layer::Top);
            assert_eq!(visual.window.keyboard_mode(),KeyboardMode::None);
            assert!(!visual.picture.can_target());
            assert!(ui.picture_is_blank(&visual.picture));
        }
        ui.switch_art(ArtOwner::Neither);
        assert!(ui.picture_is_blank(&ui.picture)&&ui.picture.opacity()==1.);
        assert!(ui.picture_is_blank(&ui.drag_visual.borrow().as_ref().unwrap().picture));
        ui.switch_art(ArtOwner::Temporary);
        assert!(ui.picture_is_blank(&ui.picture));
        assert!(!ui.picture_is_blank(&ui.drag_visual.borrow().as_ref().unwrap().picture));
        let texture=ui.current_texture().unwrap();ui.paint(&texture);
        assert!(ui.picture_is_blank(&ui.picture));
        ui.cancel_drag();
        assert!(ui.picture.paintable().is_some()&&!ui.picture_is_blank(&ui.picture)&&ui.picture.opacity()==1.);
        assert!(ui.drag_visual.borrow().is_none()&&ui.handoff_timer.borrow().is_none()&&ui.handoff_tick.borrow().is_none());
        assert_eq!(ui.app.windows().len(),2);
        // Fallback preserves the original pointer origin and only disables
        // visual transfer for this grab. Release still applies one offset.
        let before=ui.position.get();
        ui.begin_drag(0.,0.);ui.create_drag_visual(before);ui.switch_art(ArtOwner::Neither);
        ui.fallback_live();
        assert_eq!(ui.drag_origin.get(),Some(before));
        assert!(ui.live_drag_disabled.get()&&ui.drag_visual.borrow().is_none());
        assert!(!ui.picture_is_blank(&ui.picture));
        ui.end_drag(0.,0.);
        assert_eq!(ui.position.get(),before);assert!(!ui.live_drag_disabled.get());
    }
    let (len,delays,cells)={
        let clip=ui.clip.borrow();let clip=clip.as_ref().expect("stage-one animation");
        assert!(clip.frames.len()>1 && clip.input_cells>0 && clip.input_cells<((PET_SIZE/4)*(PET_SIZE/4)) as usize);
        (clip.frames.len(),clip.frames.iter().map(|f|f.delay_ms).sum::<u64>(),clip.input_cells)
    };
    smoke_play(&ui,len);
    assert_eq!(ui.frame.get(),0,"idle must loop");
    let reaction=animation::ClipSpec{path:"moods/stage-1/happy.gif".into(),once:true};
    ui.set_clip(reaction,true);
    let reaction_len=ui.clip.borrow().as_ref().unwrap().frames.len();
    smoke_play(&ui,reaction_len);
    assert_eq!(ui.frame.get(),0);
    assert_eq!(ui.clip.borrow().as_ref().unwrap().spec.path,PathBuf::from("moods/stage-1/idle.gif"),"one-shot must return to idle");
    // Simulate the precise persisted stage-one partial leaf with real core
    // care events, not the owner's state or clock. Restored phase has no loop.
    let qualify=|state:&mut PetState| {
        for _ in 0..=20 {
            for (action,_,_) in ACTIONS {
                let out=state.perform(action);
                if out.qualifying {return out}
            }
            state.tick(monsti_core::NEED_DECAY_PERIOD_SECS);
        }
        panic!("no genuine care available");
    };
    let mut growing=PetState::new();for _ in 0..7 {qualify(&mut growing);}
    assert_eq!(growing.unfold_progress(),Some(2));
    *ui.state.borrow_mut()=serde_json::from_slice(&serde_json::to_vec(&growing)?)?;
    ui.set_base();
    {let c=ui.clip.borrow();let c=c.as_ref().unwrap();assert_eq!(c.spec.path,PathBuf::from("growth/growth-1-to-2/step-2.png"));assert_eq!(c.frames.len(),1);assert!(!c.spec.once);}
    assert!(ui.animation_timer.borrow().is_none());
    let grew=qualify(&mut ui.state.borrow_mut());
    assert_eq!(grew.reaction,monsti_core::Reaction::Grew);
    ui.set_clip(animation::reaction(&ui.state.borrow(),grew.reaction),true);
    let finish_len=ui.clip.borrow().as_ref().unwrap().frames.len();
    assert!(animation::is_growth_finish(&ui.clip.borrow().as_ref().unwrap().spec));
    ui.advance_frame();let frame_before_inspect=ui.frame.get();
    ui.care(Action::Inspect);assert_eq!(ui.frame.get(),frame_before_inspect);
    assert!(animation::is_growth_finish(&ui.clip.borrow().as_ref().unwrap().spec));
    smoke_play(&ui,finish_len-1);
    assert_eq!(ui.clip.borrow().as_ref().unwrap().spec.path,PathBuf::from("moods/stage-2/idle.gif"));
    assert_eq!(ui.state.borrow().stage(),2);
    ui.set_base();assert!(!animation::is_growth_finish(&ui.clip.borrow().as_ref().unwrap().spec));
    println!("MONSTI_GROWTH_SMOKE_PASS restored still; final once; inspect does not replay; next stage idle");
    *ui.state.borrow_mut()=PetState::new();ui.set_base();
    let width=ui.menu.child().unwrap().measure(Orientation::Horizontal,-1).1;
    let height=ui.menu.child().unwrap().measure(Orientation::Vertical,MENU_WIDTH).1;
    assert!(width<=MENU_WIDTH+16&&height<=MENU_HEIGHT+16,"menu geometry {width}x{height}");
    // Verify every distribution media clip uses the actual bounded runtime
    // decoder, keeping only one clip live during the sweep.
    let mut verified=0;
    for stage in 1..=5{
        for name in ["annoyed","celebrate","curious","happy","idle","love","play","proud","rest","revived","satisfied","shy","sleep","sleepy","surprised","thirsty"]{
            let spec=animation::ClipSpec{path:format!("moods/stage-{stage}/{name}.gif").into(),once:false};
            assert!(animation::load(&assets,spec)?.frames.len()>1);verified+=1;
        }
        for name in ["yellow","severe","shed","recover"]{
            let spec=animation::ClipSpec{path:format!("health/stage-{stage}/{name}.gif").into(),once:false};
            assert!(animation::load(&assets,spec)?.frames.len()>1);verified+=1;
        }
    }
    for from in 1..5{
        for name in ["step-0","step-1","step-2"]{
            let spec=animation::ClipSpec{path:format!("growth/growth-{from}-to-{}/{name}.png",from+1).into(),once:false};
            assert_eq!(animation::load(&assets,spec)?.frames.len(),1);verified+=1;
        }
        for name in ["step-3","transition"]{
            let spec=animation::ClipSpec{path:format!("growth/growth-{from}-to-{}/{name}.gif",from+1).into(),once:true};
            assert!(animation::load(&assets,spec)?.frames.len()>1);verified+=1;
        }
    }
    for stage in 1..=5{
        for direction in ["left","right","up","down"]{
            let spec=animation::ClipSpec{path:format!("drag/stage-{stage}/{direction}.gif").into(),once:false};
            assert!(animation::load(&assets,spec)?.frames.len()>1);verified+=1;
        }
    }
    for from in 1..5{
        for step in 0..3{
            for direction in ["left","right","up","down"]{
                let spec=animation::ClipSpec{path:format!("drag/growth-{from}-to-{}/step-{step}/{direction}.gif",from+1).into(),once:false};
                assert!(animation::load(&assets,spec)?.frames.len()>1);verified+=1;
            }
        }
    }
    // A drag wind selection is direction-specific and does not change needs
    // or progress; release returns to a persistent base visual.
    *ui.state.borrow_mut()=PetState::new();ui.set_base();
    ui.begin_drag(0.,0.);ui.update_wind(20.,0.);
    assert_eq!(ui.clip.borrow().as_ref().unwrap().spec.path,PathBuf::from("drag/stage-1/right.gif"));
    ui.update_wind(-20.,0.);
    assert_eq!(ui.clip.borrow().as_ref().unwrap().spec.path,PathBuf::from("drag/stage-1/left.gif"));
    ui.cancel_drag();
    assert_eq!(ui.clip.borrow().as_ref().unwrap().spec.path,PathBuf::from("moods/stage-1/idle.gif"));
    for (_,id,_) in ACTIONS {
        let spec=animation::ClipSpec{path:format!("actions/{id}.png").into(),once:false};
        assert_eq!(animation::load(&assets,spec)?.frames.len(),1);verified+=1;
    }
    // Advance only the pure planner's model time, no 3–7 minute wait or
    // real MPRIS/desktop calls. Native margin changes stay on the same
    // unmapped sprite; care state never changes.
    if ui.layer_supported{
        *ui.state.borrow_mut()=PetState::new();ui.set_base();
        let before=ui.position.get();let needs=ui.state.borrow().needs();
        let(w,h)=ui.size();let bounds=idle::Bounds::for_output(w,h,PET_SIZE,PET_SIZE).unwrap();
        let point=idle::Point{x:before.x,y:before.y};
        let plan=(0..=idle::MAX_IDLE_MS/1000+2).find_map(|_|{
            match ui.idle_planner.borrow_mut().poll(1000,true,false,point,bounds){
                idle::IdleEvent::Started(plan)=>Some(plan),_=>None,
            }
        }).expect("bounded synthetic idle plan");
        ui.start_idle(plan);assert!(ui.idle_motion.borrow().is_some());assert_eq!(ui.app.windows().len(),2);
        assert!(ui.step_idle(plan.duration_ms/2));assert_eq!(ui.position.get(),before);
        ui.cancel_idle(false);assert_eq!(ui.position.get(),before);assert!(ui.idle_motion.borrow().is_none());
        let plan=(0..=idle::MAX_IDLE_MS/1000+2).find_map(|_|{
            match ui.idle_planner.borrow_mut().poll(1000,true,false,point,bounds){
                idle::IdleEvent::Started(plan)=>Some(plan),_=>None,
            }
        }).expect("bounded synthetic idle plan");
        ui.start_idle(plan);assert!(!ui.step_idle(plan.duration_ms));
        assert_eq!(ui.position.get(),Position{x:plan.destination.x,y:plan.destination.y});
        assert_eq!(ui.state.borrow().needs(),needs);assert_eq!(ui.state.borrow().stage(),1);
        assert!(ui.idle_timer.borrow().is_none()&&ui.idle_motion.borrow().is_none());
        println!("MONSTI_IDLE_SMOKE_PASS bounded model-time motion, cancel and commit; one sprite; no music queries");
    }
    let spec=animation::ClipSpec{path:"game-over.png".into(),once:false};
    assert_eq!(animation::load(&assets,spec)?.frames.len(),1);verified+=1;
    ui.state.borrow_mut().tick(monsti_core::CARE_PERIOD_SECS*monsti_core::SHED_AT as u64);
    assert!(ui.state.borrow().is_game_over());
    ui.set_base();ui.update_menu();
    assert!(!ui.grid.get_visible()&&ui.restart.get_visible()&&!ui.confirm.get_visible());
    ui.restart.emit_clicked();assert!(ui.confirm.get_visible());
    // Test the core action and visible menu state without firing real user events.
    ui.confirm.last_child().unwrap().downcast::<Button>().unwrap().emit_clicked();
    assert!(ui.grid.get_visible()&&!ui.restart.get_visible()&&!ui.confirm.get_visible());
    ui.stop();
    assert!(ui.animation_timer.borrow().is_none()&&ui.tick_timer.borrow().is_none()&&ui.drag_timer.borrow().is_none()&&ui.handoff_timer.borrow().is_none()&&ui.handoff_tick.borrow().is_none()&&ui.drag_visual.borrow().is_none()&&ui.native_timer.borrow().is_none()&&ui.native_drag.borrow().is_none()&&ui.idle_timer.borrow().is_none()&&ui.idle_motion.borrow().is_none()&&!ui.sprite.is_mapped()&&!ui.menu.is_mapped());
    println!("MONSTI_SMOKE_PASS frames={len} duration_ms={delays} alpha_cells={cells} menu={width}x{height} media={verified} timed loop/one-shot and terminal/restart verified; no mapping or state writes");
    Ok(())
}

#[cfg(test)]
mod drag_buffer_tests{
    use super::*;
    #[test] fn playback_status_is_a_boolean_hint_only(){
        let playing=("Playing".to_variant(),).to_variant();
        let paused=("Paused".to_variant(),).to_variant();
        assert!(playback_is_playing(&playing));
        assert!(!playback_is_playing(&paused));
        assert!(!playback_is_playing(&("Playing",).to_variant()));
    }
    #[test] fn blank_texture_forces_nonempty_but_invisible_render_node(){
        let bytes=blank_rgba();
        assert_eq!(bytes.len(),(PET_SIZE*PET_SIZE*4) as usize);
        assert_eq!(bytes[3],1);
        assert_eq!(bytes.iter().filter(|&&v|v!=0).count(),1);
    }
}

fn main()->std::process::ExitCode{
    let mut args=std::env::args_os().skip(1);let mut explicit=None;let mut test=false;
    while let Some(arg)=args.next(){
        match arg.to_str(){
            Some("--assets")=>{let Some(p)=args.next()else{eprintln!("Missing asset directory");return std::process::ExitCode::FAILURE};explicit=Some(PathBuf::from(p));}
            Some("--smoke")=>test=true,
            Some("--help")|Some("-h")=>{println!("Monsti — native Wayland desktop pet\nUsage: monsti [--assets DIRECTORY] [--smoke]\nLeft drag to move; right-click for care. Relaunch to show a hidden pet.");return std::process::ExitCode::SUCCESS}
            Some("--version")=>{println!("Monsti {}",env!("CARGO_PKG_VERSION"));return std::process::ExitCode::SUCCESS}
            _=>{eprintln!("Unknown argument");return std::process::ExitCode::FAILURE}
        }
    }
    let Some(assets)=asset_dir(explicit) else {eprintln!("Monsti assets not found. Use --assets DIRECTORY.");return std::process::ExitCode::FAILURE};
    if test{
        return match smoke(assets){Ok(())=>std::process::ExitCode::SUCCESS,Err(e)=>{eprintln!("Smoke test: {e}");std::process::ExitCode::FAILURE}};
    }
    let state_path=monsti_core::default_state_path();
    let state=match PetState::load(&state_path){Ok(s)=>s,Err(e)=>{eprintln!("Could not load Monsti state; original preserved: {e}");return std::process::ExitCode::FAILURE}};
    let pos_path=state_path.with_file_name("position.json");
    let app=gtk::Application::builder().application_id(APP_ID).build();
    let holder:Rc<RefCell<Option<Rc<Ui>>>>=Rc::new(RefCell::new(None));
    let state=Rc::new(RefCell::new(Some(state)));
    let copy=holder.clone();
    app.connect_activate(move |app|{
        if let Some(ui)=copy.borrow().as_ref(){ui.show();return}
        if !gtk4_layer_shell::is_supported(){eprintln!("Monsti requires a Wayland compositor supporting wlr-layer-shell.");app.quit();return}
        apply_css();
        let Some(state)=state.borrow_mut().take()else{return};
        let ui=Ui::new(app,assets.clone(),state,Some(state_path.clone()),Some(pos_path.clone()),true);
        ui.show();*copy.borrow_mut()=Some(ui);
    });
    let copy=holder.clone();app.connect_shutdown(move |_|if let Some(ui)=copy.borrow_mut().take(){ui.stop();});
    std::process::ExitCode::from(app.run_with_args(&["monsti"]).get())
}
