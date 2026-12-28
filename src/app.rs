use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime};

use jiff::ZonedDateTime;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use sanecho::client;
use sanecho::log::{Log, Record, Reply};
use sanecho::payload::{Format, hex_dump};
use sanecho::request::{Protocol, Request};
use sanecho::session::{Store, Theme, Workspace};

use crate::ui::{Detail, Form, LogRow, MainWindow, Outcome, SessionItem, ThemeChoice};

const PROTOCOLS: [Protocol; 3] = [Protocol::Tcp, Protocol::Udp, Protocol::Tls];
const FORMATS: [Format; 3] = [Format::Ascii, Format::Text, Format::Hex];
/// Longer content would make the window slow. The log keeps all of it.
const MAX_SHOWN: usize = 64 * 1024;

pub struct App {
    window: Weak<MainWindow>,
    store: Option<Store>,
    workspace: RefCell<Workspace>,
    log: Arc<Mutex<Log>>,
}

impl App {
    /// Restores the last details and connects the window to the library.
    pub fn start(window: &MainWindow) -> Rc<Self> {
        let store = Store::in_home();
        let loaded = match &store {
            Some(store) => store.load(),
            None => Err("Sessions cannot be saved: there is no home folder".into()),
        };
        let app = Rc::new(App {
            window: window.as_weak(),
            store,
            workspace: RefCell::default(),
            log: Arc::default(),
        });
        let workspace = loaded.unwrap_or_else(|error| {
            app.show_error(&error);
            Workspace::default()
        });

        window.set_form(to_form(&workspace.last));
        window.set_session_name(workspace.open.clone().unwrap_or_default().into());
        window
            .global::<crate::ui::Theme>()
            .set_choice(match workspace.theme {
                Theme::System => ThemeChoice::System,
                Theme::Light => ThemeChoice::Light,
                Theme::Dark => ThemeChoice::Dark,
            });
        app.show_workspace(workspace);
        app.connect(window);
        app
    }

    /// Keeps the form for the next start.
    pub fn remember(&self) {
        let last = from_form(self.window().get_form());
        self.update(|workspace| workspace.last = last);
    }

    fn connect(self: &Rc<Self>, window: &MainWindow) {
        macro_rules! on {
            ($callback:ident, |$app:ident $(, $argument:ident)*| $body:expr) => {{
                let $app = self.clone();
                window.$callback(move |$($argument),*| $body);
            }};
        }
        on!(on_send, |app| app.send());
        on!(on_save, |app| {
            app.save();
        });
        on!(on_convert_payload, |app, format| app
            .convert_payload(format));
        on!(on_open, |app, name| app.ask_or_open(name));
        on!(on_decide_changes, |app, save| app.decide_changes(save));
        on!(on_delete, |app, name| app.delete(&name));
        on!(on_select_record, |app, id| app.select(id));
        on!(on_reuse, |app| app.reuse());
        on!(on_refresh_detail, |app| show_detail(
            &app.window(),
            &app.log()
        ));
        on!(on_refresh_log, |app| show_log(&app.window(), &app.log()));
        on!(on_clear_log, |app| app.clear_log());
        on!(on_theme_changed, |app| app.save_theme());
    }

    fn window(&self) -> MainWindow {
        self.window.unwrap()
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        lock(&self.log)
    }

    fn show_error(&self, error: &str) {
        self.window().set_message(error.into());
        self.window().set_message_is_error(true);
    }

    fn show_message(&self, message: &str) {
        self.window().set_message(message.into());
        self.window().set_message_is_error(false);
    }

    fn send(&self) {
        let window = self.window();
        let request = from_form(window.get_form());
        let prepared = match request.prepare() {
            Ok(prepared) => prepared,
            Err(error) => return self.show_error(&error),
        };
        self.show_message("");
        self.remember();

        let id = self.log().start(request, prepared.payload.clone());
        self.select(id as i32);
        show_log(&window, &self.log());

        let log = self.log.clone();
        let window = self.window.clone();
        thread::spawn(move || {
            let reply = client::send(&prepared);
            lock(&log).finish(id, reply);
            let _ = window.upgrade_in_event_loop(move |window| {
                show_log(&window, &lock(&log));
                if window.get_selected() == id as i32 {
                    show_detail(&window, &lock(&log));
                }
            });
        });
    }

    fn save(&self) -> bool {
        let window = self.window();
        let request = from_form(window.get_form());
        let typed = window.get_session_name();
        let name = match typed.trim() {
            "" if request.host.trim().is_empty() => {
                self.show_error("Enter a session name to save these details");
                return false;
            }
            "" => format!("{} {}", request.protocol, request.target()),
            typed => typed.into(),
        };
        let open = self.workspace.borrow().open.clone();
        if open.as_ref() != Some(&name) && self.workspace.borrow().session(&name).is_some() {
            self.show_error(&format!("There is already a session named {name}"));
            return false;
        }
        let saved = self.update(|workspace| {
            workspace.save_session(&name, request);
        });
        if saved {
            window.set_session_name(name.as_str().into());
            self.show_message(&format!("Saved {name}"));
        }
        saved
    }

    fn convert_payload(&self, format: i32) {
        let window = self.window();
        let mut form = window.get_form();
        if form.format == format {
            return;
        }
        let (from, to) = (FORMATS[form.format as usize], FORMATS[format as usize]);
        match from.convert(to, &form.payload) {
            Ok(payload) => {
                form.payload = payload.into();
                form.format = format;
                window.set_form(form);
                self.show_message("");
            }
            Err(error) => self.show_error(&error),
        }
    }

    fn has_changes(&self) -> bool {
        let request = from_form(self.window().get_form());
        let workspace = self.workspace.borrow();
        let saved = workspace
            .open
            .as_ref()
            .and_then(|name| workspace.session(name));
        match saved {
            Some(session) => session.request != request,
            None => request != Request::default(),
        }
    }

    fn ask_or_open(&self, name: SharedString) {
        let window = self.window();
        window.set_next_session(name.clone());
        if self.has_changes() {
            window.set_ask_about_changes(true);
        } else {
            self.open(&name);
        }
    }

    fn decide_changes(&self, save: bool) {
        self.window().set_ask_about_changes(false);
        if !save || self.save() {
            self.open(&self.window().get_next_session());
        }
    }

    /// An empty name starts a new, unsaved request.
    fn open(&self, name: &str) {
        let request = match self.workspace.borrow().session(name) {
            Some(session) => session.request.clone(),
            None => Request::default(),
        };
        let window = self.window();
        window.set_form(to_form(&request));
        window.set_session_name(name.into());
        self.show_message("");
        self.update(|workspace| {
            workspace.last = request;
            workspace.open = Some(name.to_string()).filter(|name| !name.is_empty());
        });
    }

    fn delete(&self, name: &str) {
        if self.update(|workspace| workspace.delete_session(name)) {
            self.show_message(&format!("Deleted {name}"));
        }
    }

    fn select(&self, id: i32) {
        let window = self.window();
        window.set_selected(id);
        show_detail(&window, &self.log());
    }

    fn reuse(&self) {
        let window = self.window();
        if let Some(record) = self.log().get(window.get_selected() as u64) {
            window.set_form(to_form(&record.request));
        }
    }

    fn clear_log(&self) {
        self.log().clear();
        self.select(0);
        show_log(&self.window(), &self.log());
    }

    fn save_theme(&self) {
        let theme = match self.window().global::<crate::ui::Theme>().get_choice() {
            ThemeChoice::System => Theme::System,
            ThemeChoice::Light => Theme::Light,
            ThemeChoice::Dark => Theme::Dark,
        };
        self.update(|workspace| workspace.theme = theme);
    }

    /// Changes the saved workspace and shows the result, or why it failed.
    fn update(&self, change: impl FnOnce(&mut Workspace)) -> bool {
        let Some(store) = &self.store else {
            self.show_error("Sessions cannot be saved: there is no home folder");
            return false;
        };
        match store.update(change) {
            Ok(workspace) => {
                self.show_workspace(workspace);
                true
            }
            Err(error) => {
                self.show_error(&error);
                false
            }
        }
    }

    fn show_workspace(&self, workspace: Workspace) {
        let items: Vec<SessionItem> = workspace
            .sessions
            .iter()
            .map(|session| SessionItem {
                name: session.name.as_str().into(),
                protocol: session.request.protocol.to_string().into(),
                target: session.request.target().into(),
            })
            .collect();
        let window = self.window();
        window.set_sessions(ModelRc::new(VecModel::from(items)));
        window.set_open_session(workspace.open.clone().unwrap_or_default().into());
        self.workspace.replace(workspace);
    }
}

/// The log is only read and appended to, so it stays usable after a panic.
fn lock(log: &Mutex<Log>) -> MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn to_form(request: &Request) -> Form {
    let position = |found: Option<usize>| found.unwrap_or(0) as i32;
    Form {
        protocol: position(PROTOCOLS.iter().position(|p| *p == request.protocol)),
        host: request.host.as_str().into(),
        port: request.port.as_str().into(),
        payload: request.payload.as_str().into(),
        format: position(FORMATS.iter().position(|f| *f == request.format)),
        wait: request.wait_ms.as_str().into(),
        verify: request.verify_certificate,
    }
}

fn from_form(form: Form) -> Request {
    Request {
        protocol: PROTOCOLS[form.protocol as usize],
        host: form.host.into(),
        port: form.port.into(),
        payload: form.payload.into(),
        format: FORMATS[form.format as usize],
        wait_ms: form.wait.into(),
        verify_certificate: form.verify,
    }
}

/// Lists the records that match the filter, newest first.
fn show_log(window: &MainWindow, log: &Log) {
    let filter = window.get_filter().to_lowercase();
    let protocol = match window.get_filter_protocol() {
        0 => None,
        index => Some(PROTOCOLS[index as usize - 1]),
    };
    let rows: Vec<LogRow> = log
        .records()
        .rev()
        .filter(|record| protocol.is_none_or(|p| p == record.request.protocol))
        .filter(|record| filter.is_empty() || matches(record, &filter))
        .map(to_row)
        .collect();
    window.set_log(ModelRc::new(VecModel::from(rows)));
    window.set_log_total(log.records().count() as i32);
}

fn matches(record: &Record, filter: &str) -> bool {
    let contains = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .to_lowercase()
            .contains(filter)
    };
    record.request.target().to_lowercase().contains(filter)
        || contains(&record.payload)
        || record.reply.as_ref().is_some_and(|r| contains(&r.received))
}

fn outcome(reply: Option<&Reply>) -> Outcome {
    match reply {
        None => Outcome::Waiting,
        Some(reply) if reply.error.is_some() => Outcome::Failed,
        Some(reply) if reply.first_response.is_none() => Outcome::Silent,
        Some(_) => Outcome::Answered,
    }
}

fn to_row(record: &Record) -> LogRow {
    let reply = record.reply.as_ref();
    let outcome = outcome(reply);
    let first = reply
        .and_then(|reply| reply.first_response)
        .unwrap_or_default();
    let result = match outcome {
        Outcome::Waiting => "Waiting".into(),
        Outcome::Answered => format_time(first),
        Outcome::Silent => "No response".into(),
        Outcome::Failed => "Failed".into(),
    };
    LogRow {
        id: record.id as i32,
        time: local_time(record.started, "%H:%M:%S%.3f").into(),
        protocol: record.request.protocol.to_string().into(),
        target: record.request.target().into(),
        sent: format_size(reply.map_or(record.payload.len(), |reply| reply.bytes_sent)).into(),
        received: reply
            .map_or(String::new(), |reply| format_size(reply.received.len()))
            .into(),
        result: result.into(),
        outcome,
        echo: ((first.as_secs_f32() * 1000.0).max(1.0).log10() / 4.0).min(1.0),
    }
}

/// Fills the panel beside the request with the selected record.
fn show_detail(window: &MainWindow, log: &Log) {
    let detail = match log.get(window.get_selected() as u64) {
        Some(record) => to_detail(record, window.get_detail_part(), window.get_detail_format()),
        None => Detail::default(),
    };
    window.set_detail(detail);
}

fn to_detail(record: &Record, part: i32, format: i32) -> Detail {
    let reply = record.reply.as_ref();
    let outcome = outcome(reply);
    let title = match (outcome, reply) {
        (Outcome::Answered, Some(reply)) => {
            let first = reply.first_response.unwrap_or_default();
            format!("Response {} in {}", record.id, format_time(first))
        }
        (Outcome::Silent, _) => format!("No response to request {}", record.id),
        (Outcome::Failed, _) => format!("Request {} failed", record.id),
        _ => format!("Waiting for response {}", record.id),
    };

    let bytes = match part {
        0 => reply.map_or(&[][..], |reply| &reply.received),
        1 => &record.payload,
        _ => {
            return Detail {
                title: title.into(),
                outcome,
                text: connection_text(record).into(),
                note: "".into(),
            };
        }
    };
    let shown = &bytes[..bytes.len().min(MAX_SHOWN)];
    let error = reply.and_then(|reply| reply.error.clone());
    let text = match (part, error) {
        (0, Some(error)) if bytes.is_empty() => error,
        _ => match FORMATS[format as usize] {
            Format::Hex => hex_dump(shown),
            format => format.encode(shown),
        },
    };
    let note = if shown.len() < bytes.len() {
        format!(
            "First {} of {}",
            format_size(shown.len()),
            format_size(bytes.len())
        )
    } else {
        format_size(bytes.len())
    };
    Detail {
        title: title.into(),
        outcome,
        text: text.into(),
        note: note.into(),
    }
}

fn connection_text(record: &Record) -> String {
    let started = local_time(record.started, "%Y-%m-%d %H:%M:%S%.3f");
    let mut lines = vec![
        format!("Started   {started}"),
        format!(
            "To        {} {}",
            record.request.protocol,
            record.request.target()
        ),
    ];
    if let Some(reply) = &record.reply {
        let address = |a: Option<std::net::SocketAddr>| a.map_or("-".into(), |a| a.to_string());
        lines.push(format!("Local     {}", address(reply.local)));
        lines.push(format!("Remote    {}", address(reply.remote)));
        lines.push(format!("Finished  {}", format_time(reply.duration)));
        lines.push(String::new());
        for event in &reply.events {
            lines.push(format!("{:>9}  {}", format_time(event.at), event.text));
        }
    }
    lines.join("\n")
}

fn local_time(time: SystemTime, format: &str) -> String {
    match ZonedDateTime::try_from(time) {
        Ok(time) => time.strftime(format).to_string(),
        Err(_) => "-".into(),
    }
}

fn format_size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn format_time(time: Duration) -> String {
    let ms = time.as_secs_f64() * 1000.0;
    match ms {
        0.0..10.0 => format!("{ms:.1} ms"),
        10.0..1000.0 => format!("{ms:.0} ms"),
        _ => format!("{:.2} s", ms / 1000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_survives_the_form() {
        let request = Request {
            protocol: Protocol::Tls,
            host: "example.com".into(),
            port: "443".into(),
            payload: "48 69".into(),
            format: Format::Hex,
            wait_ms: "1500".into(),
            verify_certificate: false,
        };
        assert_eq!(from_form(to_form(&request)), request);
    }

    #[test]
    fn times_have_milliseconds() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_millis(1_042);
        assert!(local_time(time, "%H:%M:%S%.3f").ends_with(":01.042"));
    }

    #[test]
    fn sizes_and_times_are_short() {
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(4 * 1024 * 1024), "4.0 MB");
        assert_eq!(format_time(Duration::from_micros(1540)), "1.5 ms");
        assert_eq!(format_time(Duration::from_millis(5000)), "5.00 s");
    }
}
