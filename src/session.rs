use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::request::Request;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub name: String,
    pub request: Request,
}

/// Everything that is remembered between runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    /// The form as it was last left.
    pub last: Request,
    /// Name of the open session.
    pub open: Option<String>,
    pub sessions: Vec<Session>,
    pub theme: Theme,
    /// Percent of the width that the request takes, once it was changed.
    pub request_width: Option<u8>,
    pub log_minimized: bool,
}

impl Workspace {
    pub fn session(&self, name: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.name == name)
    }

    /// Adds a session, or replaces the one with the same name, and opens it.
    pub fn save_session(&mut self, name: &str, request: Request) {
        match self.sessions.iter_mut().find(|s| s.name == name) {
            Some(session) => session.request = request.clone(),
            None => self.add_session(name, request.clone()),
        }
        self.last = request;
        self.open = Some(name.into());
    }

    /// Copies a session under a new name and returns that name.
    pub fn duplicate_session(&mut self, name: &str) -> Option<String> {
        let request = self.session(name)?.request.clone();
        let mut copy = format!("{name} copy");
        let mut number = 2;
        while self.session(&copy).is_some() {
            copy = format!("{name} copy {number}");
            number += 1;
        }
        self.add_session(&copy, request);
        Some(copy)
    }

    pub fn rename_session(&mut self, name: &str, new_name: &str) -> Result<(), String> {
        if new_name.is_empty() {
            return Err("Enter a session name".into());
        }
        if new_name != name && self.session(new_name).is_some() {
            return Err(format!("There is already a session named {new_name}"));
        }
        let session = self.sessions.iter_mut().find(|s| s.name == name);
        let session = session.ok_or(format!("There is no session named {name} any more"))?;
        session.name = new_name.into();
        self.sort_sessions();
        if self.open.as_deref() == Some(name) {
            self.open = Some(new_name.into());
        }
        Ok(())
    }

    fn sort_sessions(&mut self) {
        self.sessions.sort_by_key(|s| s.name.to_lowercase());
    }

    fn add_session(&mut self, name: &str, request: Request) {
        self.sessions.push(Session {
            name: name.into(),
            request,
        });
        self.sort_sessions();
    }

    pub fn delete_session(&mut self, name: &str) {
        self.sessions.retain(|session| session.name != name);
        if self.open.as_deref() == Some(name) {
            self.open = None;
        }
    }
}

/// The file that holds the workspace. Only its owner can read it.
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Store { path }
    }

    pub fn in_home() -> Option<Self> {
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
        Some(Store::new(config.join("sanecho/sessions.json")))
    }

    pub fn load(&self) -> Result<Workspace, String> {
        match fs::read(&self.path) {
            Ok(json) => serde_json::from_slice(&json)
                .map_err(|e| format!("Could not read {}: {e}", self.path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Workspace::default()),
            Err(e) => Err(format!("Could not read {}: {e}", self.path.display())),
        }
    }

    /// Reads the file again before changing it, so that two open windows do
    /// not undo each other's work. An unreadable file is never overwritten.
    pub fn update(&self, change: impl FnOnce(&mut Workspace)) -> Result<Workspace, String> {
        let mut workspace = self.load()?;
        change(&mut workspace);
        self.write(&workspace)
            .map_err(|e| format!("Could not save {}: {e}", self.path.display()))?;
        Ok(workspace)
    }

    fn write(&self, workspace: &Workspace) -> io::Result<()> {
        let folder = self.path.parent().ok_or(ErrorKind::InvalidInput)?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;

        // Written beside the old file and then renamed, so a crash leaves
        // either the old file or the new one.
        let temporary = self.path.with_extension("json.new");
        match fs::remove_file(&temporary) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(workspace)?)?;
        file.sync_all()?;
        fs::rename(&temporary, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = env::temp_dir().join(format!("sanecho-{}-{name}", std::process::id()));
            Folder(path)
        }

        fn store(&self) -> Store {
            Store::new(self.0.join("config/sessions.json"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn request(host: &str) -> Request {
        Request {
            host: host.into(),
            port: "9000".into(),
            payload: "STATUS\\r\\n".into(),
            ..Request::default()
        }
    }

    #[test]
    fn the_last_details_come_back_after_a_restart() {
        let folder = Folder::new("restart");
        assert_eq!(folder.store().load().unwrap(), Workspace::default());

        folder.store().update(|w| w.last = request("a")).unwrap();
        assert_eq!(folder.store().load().unwrap().last, request("a"));
    }

    #[test]
    fn sessions_are_added_replaced_and_deleted_by_name() {
        let mut workspace = Workspace::default();
        workspace.save_session("beta", request("b"));
        workspace.save_session("Alpha", request("a"));
        workspace.save_session("beta", request("b2"));
        let names: Vec<&str> = workspace.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "beta"]);
        assert_eq!(workspace.session("beta").unwrap().request, request("b2"));
        assert_eq!(workspace.open.as_deref(), Some("beta"));

        workspace.delete_session("beta");
        assert_eq!(workspace.open, None);
        assert_eq!(workspace.sessions.len(), 1);
    }

    #[test]
    fn a_duplicate_gets_its_own_name() {
        let mut workspace = Workspace::default();
        workspace.save_session("beta", request("b"));
        for copy in ["beta copy", "beta copy 2", "beta copy 3"] {
            assert_eq!(workspace.duplicate_session("beta").as_deref(), Some(copy));
            assert_eq!(workspace.session(copy).unwrap().request, request("b"));
        }
        assert_eq!(workspace.open.as_deref(), Some("beta"));
        assert_eq!(workspace.duplicate_session("gone"), None);
        assert_eq!(workspace.sessions.len(), 4);
    }

    #[test]
    fn a_session_is_renamed_but_never_replaces_another() {
        let mut workspace = Workspace::default();
        workspace.save_session("alpha", request("a"));
        workspace.save_session("beta", request("b"));
        workspace.rename_session("beta", "Aardvark").unwrap();
        assert_eq!(workspace.sessions[0].name, "Aardvark");
        assert_eq!(workspace.sessions[0].request, request("b"));
        assert_eq!(workspace.open.as_deref(), Some("Aardvark"));

        workspace.rename_session("alpha", "Alpha").unwrap();
        for (name, new_name) in [("Alpha", "Aardvark"), ("Alpha", ""), ("gone", "new")] {
            assert!(workspace.rename_session(name, new_name).is_err());
        }
        assert_eq!(workspace.session("Alpha").unwrap().request, request("a"));
        assert_eq!(workspace.sessions.len(), 2);
    }

    #[test]
    fn two_windows_keep_each_others_sessions() {
        let folder = Folder::new("windows");
        let (first, second) = (folder.store(), folder.store());
        first
            .update(|w| w.save_session("one", request("1")))
            .unwrap();
        let workspace = second
            .update(|w| w.save_session("two", request("2")))
            .unwrap();
        assert_eq!(workspace.sessions.len(), 2);
    }

    #[test]
    fn only_the_owner_can_read_the_file() {
        let folder = Folder::new("private");
        let store = folder.store();
        store.update(|_| {}).unwrap();
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.path), 0o600);
        assert_eq!(mode(store.path.parent().unwrap()), 0o700);
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        let folder = Folder::new("damaged");
        let store = folder.store();
        store.update(|_| {}).unwrap();
        fs::write(&store.path, "{ broken").unwrap();
        assert!(store.load().is_err());
        assert!(store.update(|w| w.open = None).is_err());
        assert_eq!(fs::read_to_string(&store.path).unwrap(), "{ broken");
    }
}
