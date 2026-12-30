mod animation;
mod position;

use gtk4::{self as gtk, gdk, gio, glib, prelude::*, Align, Box as GtkBox, Button, Orientation};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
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

struct Ui {
    app:gtk::Application,
    sprite:gtk::ApplicationWindow,
    menu:gtk::ApplicationWindow,
    input:GtkBox,
    visual:gtk::ApplicationWindow,
    artwork:gtk::Picture,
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
    drag_delta:Cell<Option<(f64,f64)>>,
    drag_timer:RefCell<Option<glib::SourceId>>,
    visual_position:Cell<Option<Position>>,
}

impl Ui {
    fn new(app:&gtk::Application,assets:PathBuf,state:PetState,state_path:Option<PathBuf>,pos_path:Option<PathBuf>,allow_layer:bool)->Rc<Self>{
        let monitor=primary_monitor();
        let (w,h)=monitor.as_ref().map(|m|{let g=m.geometry();(g.width(),g.height())}).unwrap_or((1920,1080));
        let position=pos_path.as_ref().and_then(|p|position::load(p).ok()).unwrap_or_else(||Position::default_for(w,h)).clamped(w,h,PET_SIZE,PET_SIZE);
        let supported=allow_layer && gtk4_layer_shell::is_supported();
        let sprite=gtk::ApplicationWindow::builder().application(app).title("Monsti").decorated(false).resizable(false).default_width(PET_SIZE).default_height(PET_SIZE).hide_on_close(true).build();
        sprite.add_css_class("monsti-sprite");sprite.set_cursor_from_name(Some("default"));
        layer(&sprite,"monsti-input",monitor.as_ref(),Layer::Overlay,supported);
        // The input anchor is permanently transparent and never renders
        // artwork. It receives only the sprite's alpha-shaped pointer area.
        let input=GtkBox::new(Orientation::Vertical,0);
        input.set_size_request(PET_SIZE,PET_SIZE);input.set_can_target(true);
        input.set_tooltip_text(Some("Monsti — drag with left mouse; right click for care"));
        sprite.set_child(Some(&input));
        // Exactly one visible sprite at all times. Its layer is pointer
        // transparent and can move independently of the stationary grab anchor.
        let visual=gtk::ApplicationWindow::builder().application(app).title("Monsti").decorated(false).resizable(false).default_width(PET_SIZE).default_height(PET_SIZE).hide_on_close(true).build();
        visual.add_css_class("monsti-sprite");visual.set_focusable(false);
        // The input anchor is higher than the empty-input artwork. This
        // does not depend on same-layer ordering or whether the compositor
        // searches lower sibling surfaces when the top sibling rejects input.
        layer(&visual,"monsti-pet",monitor.as_ref(),Layer::Top,supported);
        let artwork=gtk::Picture::new();
        artwork.set_can_shrink(true);artwork.set_can_target(false);
        artwork.set_size_request(PET_SIZE,PET_SIZE);visual.set_child(Some(&artwork));
        visual.connect_realize(|window|{
            if let Some(surface)=window.surface(){surface.set_input_region(&gtk::cairo::Region::create());}
        });
        visual.connect_map(|window|{
            if let Some(surface)=window.surface(){surface.set_input_region(&gtk::cairo::Region::create());}
        });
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
        let this=Rc::new(Self{
            app:app.clone(),sprite,menu,input,visual,artwork,grid,meters_box,meters,restart,confirm,status,
            state:RefCell::new(state), state_path,pos_path,assets,position:Cell::new(position),monitor,layer_supported:supported,
            clip:RefCell::new(None),frame:Cell::new(0),animation_timer:RefCell::new(None),
            tick_timer:RefCell::new(None),last_tick:Cell::new(now),last_save:Cell::new(now),drag_origin:Cell::new(None),drag_delta:Cell::new(None),drag_timer:RefCell::new(None),visual_position:Cell::new(None),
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
        let weak=Rc::downgrade(&this);this.sprite.connect_map(move |_|if let Some(ui)=weak.upgrade(){ui.apply_input();ui.start_active();ui.visual.set_visible(true);});
        let weak=Rc::downgrade(&this);this.sprite.connect_unmap(move |_|if let Some(ui)=weak.upgrade(){ui.stop();ui.menu.set_visible(false);ui.visual.set_visible(false);});
        let weak=Rc::downgrade(&this);this.visual.connect_close_request(move |_|{if let Some(ui)=weak.upgrade(){ui.hide();}glib::Propagation::Stop});
        let click=gtk::GestureClick::new();click.set_button(gdk::BUTTON_SECONDARY);
        let weak=Rc::downgrade(&this);click.connect_released(move |g,_,_,_|if let Some(ui)=weak.upgrade(){
            if ui.menu.is_visible(){ui.menu.set_visible(false);ui.update_menu();}else{ui.open_menu();}
            g.set_state(gtk::EventSequenceState::Claimed);
        });
        this.input.add_controller(click);
        let drag=gtk::GestureDrag::new();drag.set_button(gdk::BUTTON_PRIMARY);
        let weak=Rc::downgrade(&this);drag.connect_drag_begin(move |_,_,_|if let Some(ui)=weak.upgrade(){ui.begin_drag();});
        let weak=Rc::downgrade(&this);drag.connect_drag_update(move |_,dx,dy|if let Some(ui)=weak.upgrade(){ui.queue_drag(dx,dy);});
        let weak=Rc::downgrade(&this);drag.connect_drag_end(move |_,dx,dy|if let Some(ui)=weak.upgrade(){ui.end_drag(dx,dy);});
        let weak=Rc::downgrade(&this);drag.connect_cancel(move |_,_|if let Some(ui)=weak.upgrade(){ui.cancel_drag();});
        this.input.add_controller(drag);
        this.update_menu();this.set_position(position);
        this
    }

    fn size(&self)->(i32,i32){
        self.monitor.as_ref().map(|m|{let g=m.geometry();(g.width(),g.height())}).unwrap_or((1920,1080))
    }
    fn set_position(&self,pos:Position){
        let(w,h)=self.size();let p=pos.clamped(w,h,PET_SIZE,PET_SIZE);self.position.set(p);
        if self.layer_supported {self.sprite.set_margin(Edge::Left,p.x);self.sprite.set_margin(Edge::Top,p.y);}
        self.place_visual(p);
    }
    fn begin_drag(&self){
        self.cancel_drag();
        if !self.layer_supported {return}
        self.drag_origin.set(Some(self.position.get()));
        self.menu.set_visible(false);
    }
    fn queue_drag(self:&Rc<Self>,dx:f64,dy:f64){
        if self.drag_origin.get().is_none() || !self.layer_supported || !dx.is_finite() || !dy.is_finite() {return}
        self.drag_delta.set(Some((dx,dy)));
        // At most one visual margin update per frame interval.
        if self.drag_timer.borrow().is_some(){return}
        let weak=Rc::downgrade(self);
        *self.drag_timer.borrow_mut()=Some(glib::timeout_add_local_once(Duration::from_millis(16),move ||{
            if let Some(ui)=weak.upgrade(){ui.drag_timer.borrow_mut().take();ui.apply_drag();}
        }));
    }
    fn place_visual(&self,target:Position){
        if self.visual_position.get()!=Some(target){
            if self.layer_supported{
                self.visual.set_margin(Edge::Left,target.x);
                self.visual.set_margin(Edge::Top,target.y);
            }
            self.visual_position.set(Some(target));
        }
    }
    fn apply_drag(&self){
        let Some((dx,dy))=self.drag_delta.take() else{return};
        let Some(origin)=self.drag_origin.get()else{return};
        if !self.layer_supported{return}
        let(w,h)=self.size();
        let Some(target)=origin.drag_target(dx,dy,w,h) else{return};
        self.place_visual(target);
    }
    fn end_drag(&self,dx:f64,dy:f64){
        if let Some(timer)=self.drag_timer.borrow_mut().take(){timer.remove();}
        self.drag_delta.set(None);
        let Some(origin)=self.drag_origin.take()else{return};
        let (w,h)=self.size();
        let Some(target)=origin.drag_target(dx,dy,w,h)else{self.place_visual(origin);return};
        // The visible artwork is already at the target. Commit the transparent
        // input anchor once, at release; no second image or visual handoff.
        self.place_visual(target);
        if target!=origin{self.set_position(target);self.persist_position();}
    }
    fn cancel_drag(&self){
        if let Some(timer)=self.drag_timer.borrow_mut().take(){timer.remove();}
        self.drag_delta.set(None);self.drag_origin.set(None);
        self.place_visual(self.position.get());
    }
    fn paint(&self,texture:&gdk::MemoryTexture){
        self.artwork.set_paintable(Some(texture));
    }
    fn open_menu(&self){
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
    fn care(self:&Rc<Self>,action:Action){
        let result=self.state.borrow_mut().perform(action);
        self.input.set_tooltip_text(Some(result.message));
        self.update_menu();
        let spec=animation::reaction(&self.state.borrow(),result.reaction);
        self.set_clip(spec,true);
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
                let spec=animation::reaction(&ui.state.borrow(),r);
                ui.set_clip(spec,true);
            }
            if event.changed{
                ui.update_menu();
                if event.reaction.is_none() && !ui.clip.borrow().as_ref().is_some_and(|c|c.spec.once) {ui.set_base();}
            }
            if event.reaction.is_some() || now.duration_since(ui.last_save.get())>=Duration::from_secs(60){ui.persist_state();}
            if ui.state.borrow().is_game_over(){ui.tick_timer.borrow_mut().take();glib::ControlFlow::Break}else{glib::ControlFlow::Continue}
        }));
    }
    fn start_active(self:&Rc<Self>){
        self.set_base();
        self.schedule_frame();
        self.start_tick();
    }
    fn stop(&self){
        self.stop_animation();
        if let Some(timer)=self.tick_timer.borrow_mut().take(){timer.remove();}
        self.cancel_drag();
        self.persist_state();self.persist_position();
    }
    fn hide(&self){
        let mapped=self.sprite.is_mapped();
        self.menu.set_visible(false);self.sprite.set_visible(false);
        if !mapped {self.stop();}
        self.visual.set_visible(false);self.clip.borrow_mut().take();self.artwork.set_paintable(None::<&gdk::Paintable>);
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
        assert_eq!(ui.visual.keyboard_mode(),KeyboardMode::None);
        assert_eq!(ui.sprite.layer(),Layer::Overlay);
        assert_eq!(ui.visual.layer(),Layer::Top);
        assert_eq!(ui.menu.layer(),Layer::Overlay);
        assert!(ui.input.can_target());
        let original=ui.position.get();
        let (w,h)=ui.size();
        let offset_x=if original.x>40{-40.}else{40.};
        let offset_y=if original.y>20{-20.}else{20.};
        let target=original.drag_target(offset_x,offset_y,w,h).unwrap();
        ui.begin_drag();
        for _ in 0..10 {ui.drag_delta.set(Some((offset_x,offset_y)));ui.apply_drag();}
        assert_eq!(ui.visual_position.get(),Some(target));
        assert_eq!(ui.position.get(),original);
        assert_eq!(ui.sprite.margin(Edge::Left),original.x);
        ui.end_drag(offset_x,offset_y);
        assert_eq!(ui.position.get(),target);
        assert_eq!(ui.visual_position.get(),Some(target));
        ui.begin_drag();ui.end_drag(0.,0.);
        assert_eq!(ui.position.get(),target);
        ui.begin_drag();ui.drag_delta.set(Some((-15.,10.)));ui.apply_drag();ui.cancel_drag();
        assert_eq!(ui.position.get(),target);
        assert_eq!(ui.visual_position.get(),Some(target));
        assert!(ui.input.first_child().is_none(),"input anchor must never contain a second visual");
        assert!(!ui.visual.is_mapped());
    }
    ui.set_base();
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
        for name in ["step-0","step-1","step-2","step-3","transition"]{
            let spec=animation::ClipSpec{path:format!("growth/growth-{from}-to-{}/{name}.gif",from+1).into(),once:false};
            assert!(animation::load(&assets,spec)?.frames.len()>1);verified+=1;
        }
    }
    for (_,id,_) in ACTIONS {
        let spec=animation::ClipSpec{path:format!("actions/{id}.png").into(),once:false};
        assert_eq!(animation::load(&assets,spec)?.frames.len(),1);verified+=1;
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
    assert!(ui.animation_timer.borrow().is_none()&&ui.tick_timer.borrow().is_none()&&!ui.sprite.is_mapped()&&!ui.menu.is_mapped()&&!ui.visual.is_mapped());
    println!("MONSTI_SMOKE_PASS frames={len} duration_ms={delays} alpha_cells={cells} menu={width}x{height} media={verified} timed loop/one-shot and terminal/restart verified; no mapping or state writes");
    Ok(())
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
