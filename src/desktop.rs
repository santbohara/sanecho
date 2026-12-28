//! The entry in the applications menu, for a copy of Sanecho that no package
//! manager installed. Desktops also take the logo in the title bar from it.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

const ENTRY: &str = include_str!("../packaging/linux/sanecho.desktop");
const ICON: &[u8] = include_bytes!("../assets/icons/sanecho-256.png");

pub struct MenuEntry {
    program: PathBuf,
    entry: PathBuf,
    icon: PathBuf,
}

impl MenuEntry {
    /// Returns nothing if a package manager already takes care of the entry.
    pub fn for_this_program() -> Option<Self> {
        let program = env::current_exe().ok()?;
        // An AppImage runs from a temporary folder, so its own path is needed.
        let program = match (env::var_os("APPDIR"), env::var_os("APPIMAGE")) {
            (Some(folder), Some(image)) if program.starts_with(&folder) => image.into(),
            _ => program,
        };
        if program.starts_with("/usr") {
            return None;
        }
        let data = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/share")))?;
        Some(MenuEntry::new(program, &data))
    }

    fn new(program: PathBuf, data: &Path) -> Self {
        MenuEntry {
            program,
            entry: data.join("applications/sanecho.desktop"),
            icon: data.join("icons/hicolor/256x256/apps/sanecho.png"),
        }
    }

    pub fn exists(&self) -> bool {
        self.entry.exists()
    }

    pub fn add(&self) -> Result<(), String> {
        let program = self
            .program
            .to_str()
            .filter(|p| !p.contains(char::is_control));
        let program = program.ok_or("The path of this program cannot be used in a menu entry")?;
        let command = ENTRY.replace("Exec=sanecho", &format!("Exec={}", quote(program)));
        write(&self.icon, ICON)
            .and_then(|()| write(&self.entry, command.as_bytes()))
            .map_err(|e| format!("Could not add the menu entry: {e}"))
    }

    pub fn remove(&self) -> Result<(), String> {
        fs::remove_file(&self.entry)
            .and_then(|()| fs::remove_file(&self.icon))
            .map_err(|e| format!("Could not remove the menu entry: {e}"))
    }
}

fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    fs::write(path, content)
}

/// Quotes a path as the Desktop Entry Specification asks. A backslash is
/// doubled once for the quotes and once more for the file.
fn quote(path: &str) -> String {
    let mut quoted = String::from('"');
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend([r"\\", c.encode_utf8(&mut [0; 4])]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_is_added_and_removed_again() {
        let data = env::temp_dir().join(format!("sanecho-{}-menu", std::process::id()));
        let entry = MenuEntry::new("/home/me/My Apps/Sanecho.AppImage".into(), &data);
        assert!(!entry.exists());
        entry.add().unwrap();
        assert!(entry.exists());
        let text = fs::read_to_string(&entry.entry).unwrap();
        assert!(
            text.contains("\nExec=\"/home/me/My Apps/Sanecho.AppImage\"\n"),
            "{text}"
        );
        assert!(text.contains("\nIcon=sanecho\n"), "{text}");
        assert_eq!(fs::read(&entry.icon).unwrap(), ICON);

        entry.remove().unwrap();
        assert!(!entry.exists() && !entry.icon.exists());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_path_cannot_add_lines_or_commands() {
        assert_eq!(
            quote(r#"/a "b" $c `d` 5% \e"#),
            r#""/a \\"b\\" \\$c \\`d\\` 5%% \\\\e""#
        );
        let entry = MenuEntry::new("/a\nExec=b".into(), Path::new("/nowhere"));
        assert!(entry.add().is_err());
    }
}
