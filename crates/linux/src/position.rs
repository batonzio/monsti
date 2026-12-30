use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

pub const PET_SIZE: i32 = 176;
pub const MENU_WIDTH: i32 = 248;
pub const MENU_HEIGHT: i32 = 225;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

impl Position {
    pub fn clamped(self, width: i32, height: i32, w: i32, h: i32) -> Self {
        Self {
            x: self.x.clamp(0, width.saturating_sub(w).max(0)),
            y: self.y.clamp(0, height.saturating_sub(h).max(0)),
        }
    }
    /// GTK GestureDrag offsets are cumulative from the press anchor. The
    /// gesture surface stays stationary until the final release commitment.
    pub fn drag_target(self,dx:f64,dy:f64,width:i32,height:i32)->Option<Self>{
        if !dx.is_finite() || !dy.is_finite(){return None}
        Some(Self{x:self.x.saturating_add(dx.round() as i32),y:self.y.saturating_add(dy.round() as i32)}
            .clamped(width,height,PET_SIZE,PET_SIZE))
    }
    pub fn default_for(width: i32, height: i32) -> Self {
        Self { x: width - PET_SIZE - 22, y: height - PET_SIZE - 62 }
            .clamped(width, height, PET_SIZE, PET_SIZE)
    }
    pub fn menu(self, width: i32, height: i32) -> Self {
        let right = self.x.saturating_add(PET_SIZE + 8);
        let x = if right.saturating_add(MENU_WIDTH) <= width {
            right
        } else {
            self.x.saturating_sub(MENU_WIDTH + 8)
        };
        Self { x, y: self.y }.clamped(width, height, MENU_WIDTH, MENU_HEIGHT)
    }
}

pub fn load(path: &Path) -> io::Result<Position> {
    let file = fs::symlink_metadata(path)?;
    if !file.is_file() || file.len() > 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid position file"));
    }
    serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
}

pub fn save(path: &Path, position: Position) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| io::Error::other("missing position parent"))?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid position target"));
    }
    let tmp = parent.join(format!(".position-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    let result = (|| {
        serde_json::to_writer(&mut file, &position).map_err(io::Error::other)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        OpenOptions::new().read(true).open(parent)?.sync_all()
    })();
    if result.is_err() { let _ = fs::remove_file(tmp); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clamps_and_flips_to_left_near_screen_edge() {
        let p = Position::default_for(1920,1080);
        let menu = p.menu(1920,1080);
        assert!(menu.x < p.x);
        assert!(menu.y + MENU_HEIGHT <= 1080);
        assert_eq!(Position{x:-100,y:i32::MAX}.clamped(1920,1080,176,176),Position{x:0,y:904});
        let p=Position{x:100,y:100};
        assert_eq!(p.menu(1920,1080).x,284);
    }
    #[test]
    fn drag_is_anchored_not_accumulated_or_fed_back(){
        let origin=Position{x:400,y:200};
        let target=origin.drag_target(40.,-20.,1920,1080).unwrap();
        assert_eq!(target,Position{x:440,y:180});
        for _ in 0..100 {assert_eq!(origin.drag_target(40.,-20.,1920,1080),Some(target));}
        // Repeated candidate motion must never alter the stationary gesture
        // origin. Release at the last offset equals the last candidate position exactly.
        assert_eq!(origin.drag_target(67.,-13.,1920,1080),Some(Position{x:467,y:187}));
        assert_eq!(origin.drag_target(0.,0.,1920,1080),Some(origin));
        assert_eq!(origin.drag_target(2000.,-2000.,1920,1080),Some(Position{x:1744,y:0}));
        assert_eq!(origin.drag_target(30.,5.,1920,1080),Some(Position{x:430,y:205}));
        assert_eq!(origin.drag_target(f64::NAN,0.,1920,1080),None);
    }
    #[test]
    fn tiny_output_never_negative() {
        assert_eq!(Position::default_for(100,120), Position{x:0,y:0});
    }
}
