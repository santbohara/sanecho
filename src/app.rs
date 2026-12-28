use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime};

use jiff::ZonedDateTime;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};

use sanecho::client;
use sanecho::desktop::MenuEntry;
use sanecho::iso8583::{
    Field, Length, Message, Size, SizeKind, Sizes, describe, is_card_data, kind_name, mask, rule,
    standard, uses_clock,
};
use sanecho::log::{Log, Record, Reply};
use sanecho::payload::{Format, hex_dump};
use sanecho::request::{Protocol, Request};
use sanecho::session::{Store, Theme, Workspace};

use crate::ui::{
    Detail, Form, Iso8583, IsoField, LogRow, LogView, MainWindow, Outcome, SessionItem, ThemeChoice,
};

const PROTOCOLS: [Protocol; 3] = [Protocol::Tcp, Protocol::Udp, Protocol::Tls];
const FORMATS: [Format; 3] = [Format::Ascii, Format::Text, Format::Hex];
/// The choice that follows the formats in the window.
const ISO8583: i32 = FORMATS.len() as i32;
const LENGTHS: [Length; 3] = [Length::None, Length::Digits, Length::Bytes];
const SIZE_KINDS: [SizeKind; 3] = [SizeKind::Fixed, SizeKind::Llvar, SizeKind::Lllvar];
/// In percent. A little more than half, so that a card number fits.
const REQUEST_WIDTH: u8 = 52;
/// Longer content would make the window slow. The log keeps all of it.
const MAX_SHOWN: usize = 64 * 1024;

pub struct App {
    window: Weak<MainWindow>,
    store: Option<Store>,
    workspace: RefCell<Workspace>,
    log: Arc<Mutex<Log>>,
    /// The session to open once the current one is saved.
    next: RefCell<Option<String>>,
    /// Field lengths of the message in the form that are not the standard ones.
    sizes: RefCell<Sizes>,
    menu_entry: Option<MenuEntry>,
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
            next: RefCell::default(),
            sizes: RefCell::default(),
            menu_entry: MenuEntry::for_this_program(),
        });
        let workspace = loaded.unwrap_or_else(|error| {
            app.show_error(&error);
            Workspace::default()
        });

        app.show_request(&workspace.last);
        window.set_session_name(workspace.open.clone().unwrap_or_default().into());
        window
            .global::<crate::ui::Theme>()
            .invoke_choose(match workspace.theme {
                Theme::System => ThemeChoice::System,
                Theme::Light => ThemeChoice::Light,
                Theme::Dark => ThemeChoice::Dark,
            });
        let width = workspace.request_width.unwrap_or(REQUEST_WIDTH);
        window.set_request_share(f32::from(width) / 100.0);
        if workspace.log_minimized {
            window.set_log_size(LogView::Minimized);
        }
        app.show_workspace(workspace);
        app.show_menu_entry();
        app.connect(window);
        app
    }

    /// Keeps the form for the next start. Card data is only kept if it was
    /// already saved in the open session.
    pub fn remember(&self) {
        let request = self.request();
        let last = if self.has_new_card_data(&request) {
            request.without_card_data()
        } else {
            request
        };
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
            app.next.take();
            app.save();
        });
        on!(on_choose_format, |app, format| app.choose_format(format));
        on!(on_add_field, |app| app.add_field());
        on!(on_remove_field, |app, index| app.remove_field(index));
        on!(on_open, |app, name| app.ask_or_open(name));
        on!(on_decide_changes, |app, save| app.decide_changes(save));
        on!(on_decide_card_data, |app, keep| app.decide_card_data(keep));
        on!(on_duplicate, |app, name| app.duplicate(&name));
        on!(on_rename, |app, name, new_name| app
            .rename(&name, new_name.trim()));
        on!(on_change_menu_entry, |app| app.change_menu_entry());
        on!(on_delete, |app, name| app.delete(&name));
        on!(on_select_record, |app, id| app.select(id));
        on!(on_view_record, |app, id| {
            app.window().set_show_record(true);
            app.select(id);
        });
        on!(on_reuse, |app| app.reuse());
        on!(on_refresh_detail, |app| show_detail(
            &app.window(),
            &app.log()
        ));
        on!(on_refresh_log, |app| show_log(&app.window(), &app.log()));
        on!(on_clear_log, |app| app.clear_log());
        on!(on_theme_changed, |app| app.save_theme());
        on!(on_layout_changed, |app| app.save_layout());

        let iso8583 = window.global::<Iso8583>();
        iso8583.on_kind_name(|kind| kind_name(&kind).into());
        iso8583.on_value_size(|value| match Format::Ascii.decode(&value) {
            Ok(bytes) => bytes.len() as i32,
            Err(_) => -1,
        });
        let app = self.clone();
        iso8583.on_choose_size_kind(move |number, kind| {
            app.choose_size_kind(number as u8, SIZE_KINDS[kind as usize]);
        });
        let app = self.clone();
        iso8583.on_change_max(move |number, max| app.change_max(number as u8, &max));
        let app = self.clone();
        iso8583.on_reset_size(move |number| {
            app.sizes.borrow_mut().remove(&(number as u8));
            app.show_sizes();
        });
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
        let request = self.request();
        let prepared = match request.prepare() {
            Ok(prepared) => prepared,
            Err(error) => return self.show_error(&error),
        };
        self.show_message("");
        self.remember();

        // An ISO 8583 request is shown as one, and others are not.
        let format = window.get_form().format;
        if (format == ISO8583) != (window.get_detail_format() == ISO8583) {
            window.set_detail_format(format);
        }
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

    /// Saves the session, or asks first if that would store card data.
    fn save(&self) {
        let request = self.request();
        if let Err(error) = self.name_for(&request) {
            self.show_error(&error);
        } else if self.has_new_card_data(&request) {
            self.window().set_ask_about_card_data(true);
        } else {
            self.save_request(request);
        }
    }

    fn decide_card_data(&self, keep: bool) {
        let request = self.request();
        self.save_request(if keep {
            request
        } else {
            request.without_card_data()
        });
    }

    fn save_request(&self, request: Request) {
        let name = match self.name_for(&request) {
            Ok(name) => name,
            Err(error) => return self.show_error(&error),
        };
        if self.update(|workspace| workspace.save_session(&name, request)) {
            self.window().set_session_name(name.as_str().into());
            self.show_message(&format!("Saved {name}"));
            if let Some(next) = self.next.take() {
                self.open(&next);
            }
        }
    }

    /// The name typed for the session, or one made from its target.
    fn name_for(&self, request: &Request) -> Result<String, String> {
        let typed = self.window().get_session_name();
        let name = match typed.trim() {
            "" if request.host.trim().is_empty() => {
                return Err("Enter a session name to save these details".into());
            }
            "" => format!("{} {}", request.protocol, request.target()),
            typed => typed.into(),
        };
        let workspace = self.workspace.borrow();
        if workspace.open.as_ref() != Some(&name) && workspace.session(&name).is_some() {
            return Err(format!("There is already a session named {name}"));
        }
        Ok(name)
    }

    fn open_session(&self) -> Option<Request> {
        let workspace = self.workspace.borrow();
        let session = workspace.session(workspace.open.as_ref()?)?;
        Some(session.request.clone())
    }

    fn has_new_card_data(&self, request: &Request) -> bool {
        let saved = self.open_session().unwrap_or_default();
        !request.same_card_data(&Request::default()) && !request.same_card_data(&saved)
    }

    fn request(&self) -> Request {
        let window = self.window();
        let sizes = self.sizes.borrow().clone();
        from_form(window.get_form(), window.get_iso_fields().iter(), sizes)
    }

    fn show_request(&self, request: &Request) {
        let window = self.window();
        let (form, fields) = to_form(request);
        window.set_added_field(0);
        window.set_form(form);
        window.set_iso_fields(ModelRc::new(VecModel::from(fields)));
        let message = request.iso8583.as_ref();
        self.sizes
            .replace(message.map_or(Sizes::new(), |message| message.sizes.clone()));
        self.show_sizes();
        window.invoke_take_focus();
    }

    /// Writes the same request in another way.
    fn choose_format(&self, format: i32) {
        let window = self.window();
        let request = self.request();
        if window.get_form().format == format {
            return;
        }
        let changed = if format == ISO8583 {
            self.split_into_fields(&request)
                .map(|message| self.show_request(&with_message(request, message)))
        } else {
            self.write_as(&request, FORMATS[format as usize])
                .map(|payload| {
                    // The fields stay in the window in case the user goes back.
                    let mut form = window.get_form();
                    form.payload = payload.into();
                    form.format = format;
                    window.set_form(form);
                    if request.iso8583.is_some() {
                        window.invoke_take_focus();
                    }
                })
        };
        match changed {
            Ok(()) => self.show_message(""),
            Err(error) => self.show_error(&error),
        }
    }

    fn split_into_fields(&self, request: &Request) -> Result<Message, String> {
        let sizes = self.sizes.borrow().clone();
        if request.payload.trim().is_empty() {
            return Ok(Message {
                sizes,
                ..Message::default()
            });
        }
        let message = Message::parse(&request.bytes()?, &sizes)
            .map_err(|error| format!("{error}. Clear the content to start a new message"))?;
        let mut form = self.window().get_form();
        form.format = ISO8583;
        let before = from_form(form, self.window().get_iso_fields().iter(), sizes);
        Ok(match before.iso8583 {
            Some(before) => message.with_clock_of(&before),
            None => message,
        })
    }

    fn write_as(&self, request: &Request, format: Format) -> Result<String, String> {
        let Some(message) = &request.iso8583 else {
            return request.format.convert(format, &request.payload);
        };
        if !message.card_data().is_empty() && !self.window().get_show_card_data() {
            return Err("This would show the card data. Choose Show card data first".into());
        }
        Ok(format.encode(&request.bytes()?))
    }

    fn add_field(&self) {
        let window = self.window();
        let typed = window.get_new_field();
        let number = typed.trim().parse().ok().filter(|n| standard(*n).is_some());
        let Some(number) = number else {
            return self.show_error("Enter a field number from 2 to 128, but not 65");
        };
        let fields = window.get_iso_fields();
        let position = fields
            .iter()
            .position(|field| field.number >= i32::from(number));
        let position = position.unwrap_or(fields.row_count());
        if fields.row_data(position).map(|field| field.number) == Some(number.into()) {
            return self.show_error(&format!("Field {number} is already there"));
        }
        window.set_added_field(number.into());
        window.set_new_field("".into());
        change_rows(&fields, |rows| {
            rows.insert(
                position,
                to_iso_field(
                    &Field {
                        number,
                        value: String::new(),
                        auto: uses_clock(number),
                    },
                    &self.sizes.borrow(),
                ),
            );
        });
        self.show_sizes();
        self.show_message("");
    }

    fn remove_field(&self, index: i32) {
        change_rows(&self.window().get_iso_fields(), |rows| {
            rows.remove(index as usize);
        });
        self.show_sizes();
        self.window().invoke_take_focus();
    }

    fn choose_size_kind(&self, number: u8, kind: SizeKind) {
        let rule = rule(number, &self.sizes.borrow());
        if let Some(rule) = rule {
            let max = rule.size.max.min(kind.limit());
            self.set_size(number, Size { kind, max });
        }
    }

    fn change_max(&self, number: u8, max: &str) -> bool {
        let rule = rule(number, &self.sizes.borrow());
        let (Some(rule), Ok(max)) = (rule, max.trim().parse()) else {
            return false;
        };
        self.set_size(number, Size { max, ..rule.size })
    }

    fn set_size(&self, number: u8, size: Size) -> bool {
        if !size.is_valid() {
            return false;
        }
        if standard(number).is_some_and(|rule| rule.size == size) {
            self.sizes.borrow_mut().remove(&number);
        } else {
            self.sizes.borrow_mut().insert(number, size);
        }
        self.show_sizes();
        true
    }

    /// Shows the lengths beside the fields, and names the fields that have
    /// their own length without being in the message.
    fn show_sizes(&self) {
        let window = self.window();
        let sizes = self.sizes.borrow();
        let mut others: Vec<i32> = sizes.keys().map(|number| i32::from(*number)).collect();
        change_rows(&window.get_iso_fields(), |rows| {
            for (index, field) in rows.iter().enumerate() {
                others.retain(|number| *number != field.number);
                let shown = with_size(field.clone(), &sizes);
                if shown != field {
                    rows.set_row_data(index, shown);
                }
            }
        });
        let others: Vec<String> = others.iter().map(i32::to_string).collect();
        window
            .global::<Iso8583>()
            .set_other_sizes(others.join(", ").into());
    }

    fn has_changes(&self) -> bool {
        let request = self.request();
        let saved = self.open_session().unwrap_or_default();
        // Card data that was left out on purpose is not a change.
        saved != request && saved != request.without_card_data()
    }

    fn ask_or_open(&self, name: SharedString) {
        if self.has_changes() {
            self.next.replace(Some(name.into()));
            self.window().set_ask_about_changes(true);
        } else {
            self.open(&name);
        }
    }

    fn decide_changes(&self, save: bool) {
        self.window().set_ask_about_changes(false);
        if save {
            self.save();
        } else if let Some(next) = self.next.take() {
            self.open(&next);
        }
    }

    /// An empty name starts a new, unsaved request.
    fn open(&self, name: &str) {
        let request = match self.workspace.borrow().session(name) {
            Some(session) => session.request.clone(),
            None => Request::default(),
        };
        let window = self.window();
        self.show_request(&request);
        window.set_session_name(name.into());
        self.show_message("");
        self.update(|workspace| {
            workspace.last = request;
            workspace.open = Some(name.to_string()).filter(|name| !name.is_empty());
        });
    }

    /// Copies a saved session and opens the copy, ready to be changed.
    fn duplicate(&self, name: &str) {
        let mut copy = None;
        if !self.update(|workspace| copy = workspace.duplicate_session(name)) {
            return;
        }
        match copy {
            Some(copy) => {
                self.ask_or_open(copy.as_str().into());
                self.show_message(&format!("Saved {copy}"));
            }
            None => self.show_error(&format!("There is no session named {name} any more")),
        }
    }

    /// Closes the question if the name could be used.
    fn rename(&self, name: &str, new_name: &str) {
        let mut result = Ok(());
        if !self.update(|workspace| result = workspace.rename_session(name, new_name)) {
            return;
        }
        if let Err(error) = result {
            return self.show_error(&error);
        }
        let window = self.window();
        window.set_session_to_rename("".into());
        if window.get_session_name() == name {
            window.set_session_name(new_name.into());
        }
        self.show_message(&format!("Renamed to {new_name}"));
    }

    fn show_menu_entry(&self) {
        let window = self.window();
        window.set_can_change_menu_entry(self.menu_entry.is_some());
        window.set_has_menu_entry(self.menu_entry.as_ref().is_some_and(MenuEntry::exists));
    }

    fn change_menu_entry(&self) {
        let Some(entry) = &self.menu_entry else {
            return;
        };
        let (result, message) = if entry.exists() {
            (entry.remove(), "Removed from the applications menu")
        } else {
            let message = "Added to the applications menu. Start Sanecho again to see its logo";
            (entry.add(), message)
        };
        match result {
            Ok(()) => self.show_message(message),
            Err(error) => self.show_error(&error),
        }
        self.show_menu_entry();
    }

    fn delete(&self, name: &str) {
        // The form goes with its session, unless it has changes of its own.
        let is_open = self.workspace.borrow().open.as_deref() == Some(name);
        let close = is_open && !self.has_changes();
        if self.update(|workspace| workspace.delete_session(name)) {
            if close {
                self.open("");
            }
            self.show_message(&format!("Deleted {name}"));
        }
    }

    fn select(&self, id: i32) {
        let window = self.window();
        window.set_selected(id);
        show_detail(&window, &self.log());
    }

    fn reuse(&self) {
        if let Some(record) = self.log().get(self.window().get_selected() as u64) {
            self.show_request(&record.request);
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

    fn save_layout(&self) {
        let window = self.window();
        let width = (window.get_request_share() * 100.0).round() as u8;
        let minimized = window.get_log_size() == LogView::Minimized;
        self.update(|workspace| {
            workspace.request_width = Some(width);
            workspace.log_minimized = minimized;
        });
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

fn with_message(request: Request, message: Message) -> Request {
    Request {
        payload: String::new(),
        format: Format::default(),
        iso8583: Some(message),
        ..request
    }
}

/// Changes the rows in place, so the others keep their focus.
fn change_rows(fields: &ModelRc<IsoField>, change: impl FnOnce(&VecModel<IsoField>)) {
    if let Some(rows) = fields.as_any().downcast_ref() {
        change(rows);
    }
}

fn position<T: PartialEq>(list: &[T], item: T) -> i32 {
    list.iter().position(|i| *i == item).unwrap_or(0) as i32
}

fn to_form(request: &Request) -> (Form, Vec<IsoField>) {
    let message = request.iso8583.clone().unwrap_or_default();
    let form = Form {
        protocol: position(&PROTOCOLS, request.protocol),
        host: request.host.as_str().into(),
        port: request.port.as_str().into(),
        payload: request.payload.as_str().into(),
        format: match request.iso8583 {
            Some(_) => ISO8583,
            None => position(&FORMATS, request.format),
        },
        kind: message.kind.as_str().into(),
        length: position(&LENGTHS, message.length),
        wait: request.wait_ms.as_str().into(),
        verify: request.verify_certificate,
    };
    let fields = message.fields.iter();
    let fields = fields.map(|field| to_iso_field(field, &message.sizes));
    (form, fields.collect())
}

fn from_form(form: Form, fields: impl Iterator<Item = IsoField>, sizes: Sizes) -> Request {
    let request = Request {
        protocol: PROTOCOLS[form.protocol as usize],
        host: form.host.into(),
        port: form.port.into(),
        wait_ms: form.wait.into(),
        verify_certificate: form.verify,
        ..Request::default()
    };
    if form.format == ISO8583 {
        let message = Message {
            length: LENGTHS[form.length as usize],
            kind: form.kind.into(),
            fields: fields.map(from_iso_field).collect(),
            sizes,
        };
        return with_message(request, message);
    }
    Request {
        payload: form.payload.into(),
        format: FORMATS[form.format as usize],
        ..request
    }
}

fn to_iso_field(field: &Field, sizes: &Sizes) -> IsoField {
    let name = standard(field.number).map_or("Unknown", |rule| rule.name);
    let shown = IsoField {
        number: field.number.into(),
        name: name.into(),
        value: field.value.as_str().into(),
        uses_clock: uses_clock(field.number),
        auto: field.auto,
        card_data: is_card_data(field.number),
        ..IsoField::default()
    };
    with_size(shown, sizes)
}

fn with_size(field: IsoField, sizes: &Sizes) -> IsoField {
    let number = field.number as u8;
    let Some(rule) = rule(number, sizes) else {
        return field;
    };
    IsoField {
        max: rule.size.max as i32,
        size_kind: position(&SIZE_KINDS, rule.size.kind),
        own_size: sizes.contains_key(&number),
        ..field
    }
}

fn from_iso_field(field: IsoField) -> Field {
    Field {
        number: field.number as u8,
        // A value that the clock replaces is not worth keeping.
        value: if field.auto {
            String::new()
        } else {
            field.value.into()
        },
        auto: field.auto,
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
    let Some(record) = log.get(window.get_selected() as u64) else {
        return window.set_detail(Detail::default());
    };
    let detail = |part| {
        let format = window.get_detail_format();
        to_detail(record, part, format, window.get_show_card_data())
    };
    window.set_detail(detail(window.get_detail_part()));
    if window.get_show_record() {
        window.set_record_title(record_title(record).into());
        window.set_record_received(detail(0));
        window.set_record_sent(detail(1));
    }
}

fn record_title(record: &Record) -> String {
    let request = &record.request;
    let time = local_time(record.started, "%H:%M:%S%.3f");
    let (protocol, target) = (request.protocol, request.target());
    format!("Request {} at {time}, {protocol} {target}", record.id)
}

fn to_detail(record: &Record, part: i32, format: i32, show_card_data: bool) -> Detail {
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
                wrap: true,
                ..Detail::default()
            };
        }
    };
    let shown = &bytes[..bytes.len().min(MAX_SHOWN)];
    // Content that was not written as ISO 8583 is only taken for it on request.
    let may_have_card_data = format == ISO8583 || record.request.iso8583.is_some();
    let standard = Sizes::new();
    let message = record.request.iso8583.as_ref();
    let sizes = message.map_or(&standard, |message| &message.sizes);
    let masked = mask(shown, sizes);
    let has_card_data = may_have_card_data && masked != shown;
    let error = reply.and_then(|reply| reply.error.clone());
    // Columns only line up as long as their lines are not wrapped.
    let mut wrap = format != ISO8583 && FORMATS[format as usize] != Format::Hex;
    let text = match (part, error) {
        (0, Some(error)) if bytes.is_empty() => {
            wrap = true;
            error
        }
        _ if shown.is_empty() => String::new(),
        _ if format == ISO8583 => {
            describe(shown, sizes, !show_card_data).unwrap_or_else(|problem| {
                wrap = true;
                format!("{problem}. Choose ASCII, Text or Hex to see it.")
            })
        }
        _ => {
            let shown = if has_card_data && !show_card_data {
                &masked
            } else {
                shown
            };
            match FORMATS[format as usize] {
                Format::Hex => hex_dump(shown),
                format => format.encode(shown),
            }
        }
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
        wrap,
        note: note.into(),
        has_card_data,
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
            ..Request::default()
        };
        let iso8583 = with_message(
            request.clone(),
            Message {
                length: Length::Bytes,
                sizes: Sizes::from([(
                    70,
                    Size {
                        kind: SizeKind::Llvar,
                        max: 12,
                    },
                )]),
                ..Message::default()
            },
        );
        for request in [request, iso8583] {
            let (form, fields) = to_form(&request);
            let sizes = request
                .iso8583
                .as_ref()
                .map(|message| message.sizes.clone());
            let shown = from_form(form, fields.into_iter(), sizes.unwrap_or_default());
            assert_eq!(shown, request);
        }
    }

    #[test]
    fn card_data_is_shown_only_when_asked_for() {
        let card = "4000001234567890";
        let sent = format!("0200400000000000000016{card}");
        let record = |request| Record {
            id: 1,
            started: SystemTime::UNIX_EPOCH,
            request,
            payload: sent.clone().into_bytes(),
            reply: None,
        };
        let iso8583 = record(with_message(Request::default(), Message::default()));
        for format in [0, 1, ISO8583] {
            let hidden = to_detail(&iso8583, 1, format, false);
            assert!(hidden.has_card_data);
            assert!(!hidden.text.contains(card), "{}", hidden.text);
            assert!(to_detail(&iso8583, 1, format, true).text.contains(card));
        }
        let typed = record(Request::default());
        assert!(to_detail(&typed, 1, 0, false).text.contains(card));
        assert!(!to_detail(&typed, 1, ISO8583, false).text.contains(card));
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
