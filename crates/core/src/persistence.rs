//! Bounded, versioned state persistence with atomic replacement.
use crate::PetState;
use std::{
    env, error::Error, fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

pub const MAX_STATE_BYTES: usize = 8 * 1024;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum StateError {
    Io(io::Error),
    Invalid(&'static str),
    UnsupportedVersion(u8),
    TooLarge,
}
impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Local state I/O: {e}"),
            Self::Invalid(e) => write!(f, "Invalid local state: {e}"),
            Self::UnsupportedVersion(v) => write!(f, "Unsupported local state version {v}."),
            Self::TooLarge => write!(f, "Local state exceeds the size limit."),
        }
    }
}
impl Error for StateError {
    fn source(&self) -> Option<&(dyn Error + 'static)> { match self { Self::Io(e) => Some(e), _ => None } }
}
impl From<io::Error> for StateError { fn from(e: io::Error) -> Self { Self::Io(e) } }

fn absolute_env(name: &str) -> Option<PathBuf> {
    env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}
/// Local application state, separate from the source/assets directory.
/// If no home location exists, use a process-private temporary directory name
/// rather than writing into the current working tree.
pub fn default_state_path() -> PathBuf {
    if let Some(xdg) = absolute_env("XDG_STATE_HOME") { return xdg.join("monsti/state.json"); }
    #[cfg(target_os = "windows")]
    if let Some(base) = absolute_env("LOCALAPPDATA") { return base.join("Monsti/state.json"); }
    #[cfg(target_os = "macos")]
    if let Some(home) = absolute_env("HOME") { return home.join("Library/Application Support/Monsti/state.json"); }
    if let Some(home) = absolute_env("HOME").or_else(|| absolute_env("USERPROFILE")) { return home.join(".local/state/monsti/state.json"); }
    env::temp_dir().join(format!("monsti-{}", std::process::id())).join("state.json")
}

impl PetState {
    /// Missing file means a new plant, not a corrupt save. Invalid state is an
    /// explicit error so the frontend can ask for discarding it, never silently
    /// overwrite it. No elapsed time is inferred from file metadata or clocks.
    pub fn load(path: &Path) -> Result<Self, StateError> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::new()),
            Err(e) => return Err(e.into()),
        };
        if !metadata.file_type().is_file() { return Err(StateError::Invalid("Expected a regular state file.")); }
        if metadata.len() > MAX_STATE_BYTES as u64 { return Err(StateError::TooLarge); }
        let file = File::open(path)?;
        if !file.metadata()?.is_file() { return Err(StateError::Invalid("Expected a regular state file.")); }
        let mut bytes = Vec::new();
        file.take(MAX_STATE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_STATE_BYTES { return Err(StateError::TooLarge); }
        let state: Self = serde_json::from_slice(&bytes).map_err(|_| StateError::Invalid("Malformed or incompatible JSON."))?;
        state.validate()?;
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> Result<(), StateError> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| StateError::Invalid("State serialization failed."))?;
        if bytes.len() > MAX_STATE_BYTES { return Err(StateError::TooLarge); }
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).ok_or(StateError::Invalid("State path must have a parent directory."))?;
        let mut builder = fs::DirBuilder::new(); builder.recursive(true);
        #[cfg(unix)] builder.mode(0o700);
        builder.create(parent)?;
        match fs::symlink_metadata(path) {
            Ok(m) if !m.file_type().is_file() => return Err(StateError::Invalid("Refusing non-regular state destination.")),
            Ok(_) => {},
            Err(e) if e.kind() == io::ErrorKind::NotFound => {},
            Err(e) => return Err(e.into()),
        }
        let (temp, mut file) = temporary_file(parent)?;
        let result = (|| -> Result<(), StateError> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)?;
            #[cfg(unix)] File::open(parent)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() { let _ = fs::remove_file(&temp); }
        result
    }
}
fn temporary_file(parent: &Path) -> Result<(PathBuf, File), StateError> {
    for _ in 0..32 {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".monsti-{}-{serial}.tmp", std::process::id()));
        let mut options = OpenOptions::new(); options.write(true).create_new(true);
        #[cfg(unix)] options.mode(0o600);
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(StateError::Invalid("Unable to create a unique local temporary file."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, CARE_PERIOD_SECS};
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let p = env::temp_dir().join(format!("monsti-core-test-{}-{}", std::process::id(), NEXT_TEMP.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&p).unwrap(); Self(p)
        }
        fn file(&self) -> PathBuf { self.0.join("state.json") }
    }
    impl Drop for Scratch { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn missing_file_new_game_roundtrip_and_no_offline_penalty() {
        let tmp = Scratch::new(); let path = tmp.file();
        let mut pet = PetState::load(&path).unwrap();
        assert_eq!(pet, PetState::new());
        assert!(!path.exists());
        pet.tick(CARE_PERIOD_SECS - 3);
        assert!(pet.perform(Action::Water).qualifying);
        pet.save(&path).unwrap();
        let mut restored = PetState::load(&path).unwrap();
        assert_eq!(restored, pet);
        assert_eq!(restored.seconds_until_opportunity(), 3);
        assert_eq!(restored.tick(3).missed_windows, 0);
        restored.tick(CARE_PERIOD_SECS);
        restored.save(&path).unwrap();
        assert_eq!(PetState::load(&path).unwrap(), restored);
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn malformed_oversize_unknown_version_and_invalid_transition_fail_closed() {
        let tmp = Scratch::new(); let path = tmp.file();
        let invalid = |v: serde_json::Value| { fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap(); assert!(PetState::load(&path).is_err()); };
        fs::write(&path, b"broken").unwrap();
        assert!(matches!(PetState::load(&path), Err(StateError::Invalid(_))));
        assert_eq!(fs::read(&path).unwrap(), b"broken");
        fs::write(&path, vec![b'x'; MAX_STATE_BYTES + 1]).unwrap();
        assert!(matches!(PetState::load(&path), Err(StateError::TooLarge)));
        let mut v = serde_json::to_value(PetState::new()).unwrap(); v["version"] = serde_json::json!(42);
        fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        assert!(matches!(PetState::load(&path), Err(StateError::UnsupportedVersion(42))));
        for (field, bad) in [("stage", serde_json::json!(0)), ("unfold_progress", serde_json::json!(2)), ("missed", serde_json::json!(9)), ("extra", serde_json::json!(true)), ("window_elapsed_secs", serde_json::json!(CARE_PERIOD_SECS))] {
            let mut v = serde_json::to_value(PetState::new()).unwrap(); v[field] = bad; invalid(v);
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_not_loaded_or_overwritten() {
        let tmp = Scratch::new(); let path = tmp.file();
        let original = tmp.0.join("original.txt");
        fs::write(&original,b"leave me alone").unwrap();
        std::os::unix::fs::symlink(&original, &path).unwrap();
        assert!(PetState::load(&path).is_err());
        assert!(PetState::new().save(&path).is_err());
        assert_eq!(fs::read(&original).unwrap(),b"leave me alone");
    }
}
