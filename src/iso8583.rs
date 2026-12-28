//! ISO 8583:1987 messages in ASCII, with the bitmaps written as hex digits.

use std::collections::BTreeMap;
use std::ops::Range;

use jiff::civil::DateTime;
use serde::{Deserialize, Serialize};

use crate::payload::Format;

/// How the size of the message is written in front of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Length {
    None,
    /// Four ASCII digits.
    #[default]
    Digits,
    /// Two bytes, the high one first.
    Bytes,
}

/// How the length of a field is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeKind {
    /// Always the same.
    Fixed,
    /// Two digits in front of the value.
    Llvar,
    /// Three digits in front of the value.
    Lllvar,
}

impl SizeKind {
    fn prefix(self) -> usize {
        match self {
            SizeKind::Fixed => 0,
            SizeKind::Llvar => 2,
            SizeKind::Lllvar => 3,
        }
    }

    /// The longest value that can be chosen.
    pub fn limit(self) -> usize {
        match self {
            SizeKind::Llvar => 99,
            SizeKind::Fixed | SizeKind::Lllvar => 999,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub kind: SizeKind,
    pub max: usize,
}

impl Size {
    pub fn is_valid(&self) -> bool {
        (1..=self.kind.limit()).contains(&self.max)
    }
}

/// Fields whose length differs from the standard.
pub type Sizes = BTreeMap<u8, Size>;

/// A message as it is typed. Each value uses the same escapes as ASCII text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub length: Length,
    pub kind: String,
    pub fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Sizes::is_empty")]
    pub sizes: Sizes,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub number: u8,
    pub value: String,
    /// Take the value from the clock when the message is sent.
    #[serde(default)]
    pub auto: bool,
}

impl Default for Message {
    /// An echo test, the smallest message that most systems answer.
    fn default() -> Self {
        let auto = |number| Field {
            number,
            auto: true,
            ..Field::default()
        };
        let echo = Field {
            number: 70,
            value: "301".into(),
            auto: false,
        };
        Message {
            length: Length::Digits,
            kind: "0800".into(),
            fields: vec![auto(7), auto(11), echo],
            sizes: Sizes::new(),
        }
    }
}

impl Message {
    pub fn encode(&self, now: DateTime) -> Result<Vec<u8>, String> {
        if !is_kind(self.kind.as_bytes()) {
            return Err("Enter a message type such as 0200 or 0800".into());
        }
        let mut fields: Vec<&Field> = self.fields.iter().collect();
        fields.sort_by_key(|field| field.number);

        let mut bitmap = 0;
        let mut values = Vec::new();
        for field in fields {
            let number = field.number;
            let rule = rule(number, &self.sizes).ok_or(format!("There is no field {number}"))?;
            if bitmap & bit(number) != 0 {
                return Err(format!("Field {number} is there twice"));
            }
            bitmap |= bit(number);
            if number > 64 {
                bitmap |= bit(1);
            }
            let value = match clock_value(number, now) {
                Some(value) if field.auto => value.into_bytes(),
                _ => Format::Ascii
                    .decode(&field.value)
                    .map_err(|error| format!("Field {number} ({}): {error}", rule.name))?,
            };
            rule.check(number, &value)
                .map_err(|error| match field.auto {
                    true => format!("{error}. Turn off Auto to type it"),
                    false => error,
                })?;
            let prefix = rule.size.kind.prefix();
            if prefix > 0 {
                values.extend(format!("{:01$}", value.len(), prefix).bytes());
            }
            values.extend(value);
        }

        let mut bitmaps = format!("{bitmap:032X}");
        if bitmap & bit(1) == 0 {
            bitmaps.truncate(16);
        }
        let body = [self.kind.as_bytes(), bitmaps.as_bytes(), &values].concat();
        let length = match self.length {
            Length::None => Vec::new(),
            Length::Digits if body.len() <= 9999 => format!("{:04}", body.len()).into_bytes(),
            Length::Bytes if body.len() <= 65535 => (body.len() as u16).to_be_bytes().into(),
            _ => return Err("The message is too long for the length in front of it".into()),
        };
        Ok([length, body].concat())
    }

    /// Splits a complete message into fields that can be edited.
    pub fn parse(bytes: &[u8], sizes: &Sizes) -> Result<Message, String> {
        let decoded = decode(bytes, sizes)?;
        if let Some(problem) = decoded.problem {
            return Err(problem);
        }
        if decoded.rest > 0 {
            return Err(format!("{} bytes follow the message", decoded.rest));
        }
        let fields = decoded.fields.into_iter().map(|(number, range)| Field {
            number,
            value: Format::Ascii.encode(&bytes[range]).replace('\n', "\\n"),
            auto: false,
        });
        Ok(Message {
            length: decoded.length,
            kind: decoded.kind,
            fields: fields.collect(),
            sizes: sizes.clone(),
        })
    }

    /// Fields that `other` takes from the clock are taken from it here too.
    pub fn with_clock_of(mut self, other: &Message) -> Message {
        for field in &mut self.fields {
            field.auto = other
                .fields
                .iter()
                .any(|f| f.auto && f.number == field.number);
        }
        self
    }

    /// The fields that identify a card or its holder's secrets.
    pub fn card_data(&self) -> Vec<&Field> {
        let fields = self.fields.iter();
        fields
            .filter(|field| is_card_data(field.number) && !field.value.is_empty())
            .collect()
    }

    pub fn without_card_data(mut self) -> Message {
        for field in &mut self.fields {
            if is_card_data(field.number) {
                field.value.clear();
            }
        }
        self
    }
}

/// A message taken apart. Positions count from the start of the bytes.
struct Decoded {
    length: Length,
    kind: String,
    fields: Vec<(u8, Range<usize>)>,
    /// Where the part that could be read ends.
    end: usize,
    /// Bytes that follow the message.
    rest: usize,
    /// Why the fields end early.
    problem: Option<String>,
}

/// Works out by itself how the length is written, as systems do not always
/// answer the way they are asked. A reading without problems is preferred.
fn decode(bytes: &[u8], sizes: &Sizes) -> Result<Decoded, String> {
    [Length::Digits, Length::None, Length::Bytes]
        .into_iter()
        .filter_map(|length| decode_as(bytes, length, sizes))
        .min_by_key(|decoded| (decoded.problem.is_some(), decoded.rest > 0))
        .ok_or("This is not an ISO 8583 message in ASCII".into())
}

/// Every message in `bytes`, each with the position where it starts.
fn decode_all(bytes: &[u8], sizes: &Sizes) -> Result<Vec<(usize, Decoded)>, String> {
    let first = decode(bytes, sizes)?;
    let mut rest = first.rest;
    let mut messages = vec![(0, first)];
    while rest > 0 {
        let start = bytes.len() - rest;
        let Ok(next) = decode(&bytes[start..], sizes) else {
            break;
        };
        rest = next.rest;
        messages.push((start, next));
    }
    Ok(messages)
}

/// Returns nothing if there is no message type and bitmap where they belong.
fn decode_as(bytes: &[u8], length: Length, sizes: &Sizes) -> Option<Decoded> {
    let (start, size) = match length {
        Length::None => (0, bytes.len()),
        Length::Digits => (4, parse_number(bytes.get(..4)?)?),
        Length::Bytes => (2, usize::from(u16::from_be_bytes(*bytes.first_chunk()?))),
    };
    let end = (start + size).min(bytes.len());
    let body = &bytes[..end];
    let kind = body.get(start..start + 4).filter(|kind| is_kind(kind))?;
    let first = parse_bitmap(body.get(start + 4..start + 20)?)?;

    let mut decoded = Decoded {
        length,
        kind: String::from_utf8_lossy(kind).into(),
        fields: Vec::new(),
        end: start + 20,
        rest: bytes.len() - end,
        problem: None,
    };
    let left = |decoded: &Decoded| end - decoded.end;
    match decoded.read_fields(body, first, sizes) {
        Err(problem) => decoded.problem = Some(problem),
        Ok(()) if start + size > bytes.len() => {
            decoded.problem = Some(format!(
                "The length in front says {size}, but {} arrived",
                bytes.len() - start
            ));
        }
        Ok(()) if length == Length::None => decoded.rest = left(&decoded),
        Ok(()) if left(&decoded) > 0 => {
            decoded.problem = Some(format!(
                "{} bytes are left after the last field",
                left(&decoded)
            ));
        }
        Ok(()) => {}
    }
    Some(decoded)
}

impl Decoded {
    fn read_fields(&mut self, body: &[u8], first: u64, sizes: &Sizes) -> Result<(), String> {
        let mut bitmap = u128::from(first) << 64;
        if bitmap & bit(1) != 0 {
            let second = body.get(self.end..self.end + 16).and_then(parse_bitmap);
            bitmap |= u128::from(second.ok_or("The second bitmap is missing or damaged")?);
            self.end += 16;
        }
        for number in (2..=128).filter(|number| bitmap & bit(*number) != 0) {
            let rule = rule(number, sizes).ok_or(format!("Field {number} is not supported"))?;
            let name = rule.name;
            let ends = || format!("The message ends inside field {number} ({name})");
            let mut start = self.end;
            let mut size = rule.size.max;
            let prefix = rule.size.kind.prefix();
            if prefix > 0 {
                let digits = body.get(start..start + prefix).ok_or_else(ends)?;
                size = parse_number(digits)
                    .filter(|size| *size <= rule.size.max)
                    .ok_or_else(|| {
                        let digits = Format::Ascii.encode(digits);
                        format!("Field {number} ({name}) cannot have the length {digits}")
                    })?;
                start += prefix;
            }
            body.get(start..start + size).ok_or_else(ends)?;
            self.fields.push((number, start..start + size));
            self.end = start + size;
        }
        Ok(())
    }

    fn describe(self, bytes: &[u8], sizes: &Sizes) -> String {
        let length = match self.length {
            Length::None => "None in front",
            Length::Digits => "4 digits in front",
            Length::Bytes => "2 bytes in front",
        };
        let mut lines = vec![
            format!("Length  {length}"),
            format!("Type    {}  {}", self.kind, kind_name(&self.kind)),
        ];
        let numbers = self.fields.iter().map(|(number, _)| number);
        let changed: Vec<String> = numbers
            .filter(|number| sizes.contains_key(number))
            .map(u8::to_string)
            .collect();
        if !changed.is_empty() {
            lines.push(format!("Changed length of field {}", changed.join(", ")));
        }
        lines.push(String::new());
        for (number, range) in self.fields {
            let name = standard(number).map_or("", |rule| rule.name);
            let value = Format::Ascii.encode(&bytes[range]).replace('\n', "\\n");
            let meaning = if number == 39 {
                response_name(&value)
            } else {
                ""
            };
            let line = format!("{number:>3}  {name:<20}  {value}  {meaning}");
            lines.push(line.trim_end().into());
        }
        if let Some(problem) = self.problem {
            lines.extend([String::new(), problem]);
        }
        lines.join("\n")
    }
}

/// Lists the message type and every field, one on each line.
pub fn describe(bytes: &[u8], sizes: &Sizes, hide_card_data: bool) -> Result<String, String> {
    let messages = decode_all(bytes, sizes)?;
    let shown = if hide_card_data {
        mask(bytes, sizes)
    } else {
        bytes.into()
    };
    let rest = messages.last().map_or(0, |(_, last)| last.rest);
    let mut parts: Vec<String> = messages
        .into_iter()
        .map(|(start, message)| message.describe(&shown[start..], sizes))
        .collect();
    if rest > 0 {
        parts.push(format!("{rest} more bytes follow"));
    }
    Ok(parts.join("\n\n"))
}

/// Replaces card data with asterisks. Other bytes stay as they are.
pub fn mask(bytes: &[u8], sizes: &Sizes) -> Vec<u8> {
    let mut masked = bytes.to_vec();
    for (start, message) in decode_all(bytes, sizes).unwrap_or_default() {
        // The part that could not be read may contain card data as well.
        if message.problem.is_some() {
            let end = bytes.len() - message.rest;
            masked[start + message.end..end].fill(b'*');
        }
        for (number, range) in message.fields {
            // Enough of a card number stays to recognise the card.
            let hidden = match number {
                2 if range.len() >= 13 => range.start + 6..range.end - 4,
                number if is_card_data(number) => range,
                _ => continue,
            };
            masked[start..][hidden].fill(b'*');
        }
    }
    masked
}

pub fn is_card_data(number: u8) -> bool {
    matches!(number, 2 | 34 | 35 | 36 | 45 | 52 | 55)
}

pub fn uses_clock(number: u8) -> bool {
    clock_value(number, DateTime::MIN).is_some()
}

fn clock_value(number: u8, now: DateTime) -> Option<String> {
    let format = match number {
        7 => "%m%d%H%M%S",
        11 | 12 => "%H%M%S",
        13 => "%m%d",
        37 => "%H%M%S%H%M%S",
        _ => return None,
    };
    Some(now.strftime(format).to_string())
}

/// Field 1 is the highest bit.
fn bit(number: u8) -> u128 {
    1 << (128 - u32::from(number))
}

/// A version from 0 to 2, a class from 1 to 8 and two more digits.
fn is_kind(kind: &[u8]) -> bool {
    kind.len() == 4 && is_digits(kind) && kind[0] <= b'2' && (b'1'..=b'8').contains(&kind[1])
}

fn is_digits(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_digit)
}

fn parse_number(digits: &[u8]) -> Option<usize> {
    let digits = std::str::from_utf8(digits).ok()?;
    digits.parse().ok().filter(|_| is_digits(digits.as_bytes()))
}

fn parse_bitmap(digits: &[u8]) -> Option<u64> {
    if !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u64::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}

/// What a message type such as 0210 stands for.
pub fn kind_name(kind: &str) -> String {
    let &[_, class, function, _] = kind.as_bytes() else {
        return String::new();
    };
    let class = match class {
        b'1' => "Authorization",
        b'2' => "Financial",
        b'3' => "File update",
        b'4' => "Reversal",
        b'5' => "Reconciliation",
        b'6' => "Administrative",
        b'8' => "Network",
        _ => return String::new(),
    };
    let function = match function {
        b'0' => "request",
        b'1' => "response",
        b'2' => "advice",
        b'3' => "advice response",
        b'4' => "notification",
        _ => return class.into(),
    };
    format!("{class} {function}")
}

fn response_name(code: &str) -> &'static str {
    match code {
        "00" => "Approved",
        "01" | "02" => "Refer to the card issuer",
        "03" => "Invalid merchant",
        "04" => "Pick up the card",
        "05" => "Do not honour",
        "06" => "Error",
        "12" => "Invalid transaction",
        "13" => "Invalid amount",
        "14" => "Invalid card number",
        "15" => "No such issuer",
        "30" => "Format error",
        "41" => "Lost card",
        "43" => "Stolen card",
        "51" => "Not enough funds",
        "54" => "Expired card",
        "55" => "Wrong PIN",
        "57" => "Not allowed for the cardholder",
        "58" => "Not allowed for the terminal",
        "61" => "Over the withdrawal amount limit",
        "62" => "Restricted card",
        "63" => "Security violation",
        "65" => "Over the withdrawal count limit",
        "68" => "Response received too late",
        "75" => "Too many wrong PINs",
        "91" => "Issuer or switch not available",
        "92" => "No route to the institution",
        "94" => "Duplicate transmission",
        "96" => "System malfunction",
        _ => "",
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Content {
    Digits,
    /// Digits, usually after C or D for credit or debit.
    Amount,
    Hex,
    Any,
}

pub struct Rule {
    pub name: &'static str,
    pub size: Size,
    content: Content,
}

impl Rule {
    fn check(&self, number: u8, value: &[u8]) -> Result<(), String> {
        let field = format!("Field {number} ({})", self.name);
        let (size, max) = (value.len(), self.size.max);
        if size == 0 {
            return Err(format!("{field} is empty"));
        }
        if self.size.kind == SizeKind::Fixed && size != max {
            return Err(format!("{field} needs {max} characters, it has {size}"));
        }
        if size > max {
            return Err(format!(
                "{field} takes up to {max} characters, it has {size}"
            ));
        }
        let (valid, needs) = match self.content {
            Content::Digits => (is_digits(value), "digits only"),
            Content::Amount => (
                matches!(value[0], b'C' | b'D' | b'0'..=b'9') && is_digits(&value[1..]),
                "digits only, with C or D in front if needed",
            ),
            Content::Hex => (
                value.iter().all(u8::is_ascii_hexdigit),
                "hex digits only, 0 to 9 and A to F",
            ),
            Content::Any => (true, ""),
        };
        if valid {
            Ok(())
        } else {
            Err(format!("{field} takes {needs}"))
        }
    }
}

/// The standard rule, unless `sizes` has another length for the field. Such a
/// field is no longer the standard one, so it takes any characters.
pub fn rule(number: u8, sizes: &Sizes) -> Option<Rule> {
    let standard = standard(number)?;
    match sizes.get(&number).filter(|size| size.is_valid()) {
        Some(&size) => Some(Rule {
            size,
            content: Content::Any,
            ..standard
        }),
        None => Some(standard),
    }
}

/// Fields 1 and 65 are bitmaps, so they cannot be used as fields.
pub fn standard(number: u8) -> Option<Rule> {
    use Content::*;
    let (name, prefix, max, content) = match number {
        2 => ("Card number", 2, 19, Digits),
        3 => ("Processing code", 0, 6, Digits),
        4 => ("Amount", 0, 12, Digits),
        5 => ("Settlement amount", 0, 12, Digits),
        6 => ("Billing amount", 0, 12, Digits),
        7 => ("Sent date and time", 0, 10, Digits),
        8 => ("Billing fee", 0, 8, Digits),
        9 => ("Settlement rate", 0, 8, Digits),
        10 => ("Billing rate", 0, 8, Digits),
        11 => ("Trace number", 0, 6, Digits),
        12 => ("Local time", 0, 6, Digits),
        13 => ("Local date", 0, 4, Digits),
        14 => ("Expiry date", 0, 4, Digits),
        15 => ("Settlement date", 0, 4, Digits),
        16 => ("Conversion date", 0, 4, Digits),
        17 => ("Capture date", 0, 4, Digits),
        18 => ("Merchant type", 0, 4, Digits),
        19 => ("Acquirer country", 0, 3, Digits),
        20 => ("Card country", 0, 3, Digits),
        21 => ("Forwarder country", 0, 3, Digits),
        22 => ("Entry mode", 0, 3, Digits),
        23 => ("Card sequence", 0, 3, Digits),
        24 => ("Network ID", 0, 3, Digits),
        25 => ("Condition code", 0, 2, Digits),
        26 => ("Capture code", 0, 2, Digits),
        27 => ("Approval code length", 0, 1, Digits),
        28 => ("Transaction fee", 0, 9, Amount),
        29 => ("Settlement fee", 0, 9, Amount),
        30 => ("Processing fee", 0, 9, Amount),
        31 => ("Settlement proc. fee", 0, 9, Amount),
        32 => ("Acquirer ID", 2, 11, Digits),
        33 => ("Forwarder ID", 2, 11, Digits),
        34 => ("Extended card number", 2, 28, Any),
        35 => ("Track 2", 2, 37, Any),
        36 => ("Track 3", 3, 104, Any),
        37 => ("Reference number", 0, 12, Any),
        38 => ("Approval code", 0, 6, Any),
        39 => ("Response code", 0, 2, Any),
        40 => ("Service restriction", 0, 3, Any),
        41 => ("Terminal ID", 0, 8, Any),
        42 => ("Merchant ID", 0, 15, Any),
        43 => ("Merchant name", 0, 40, Any),
        44 => ("More response data", 2, 25, Any),
        45 => ("Track 1", 2, 76, Any),
        46 => ("ISO data", 3, 999, Any),
        47 => ("National data", 3, 999, Any),
        48 => ("Private data", 3, 999, Any),
        49 => ("Currency", 0, 3, Any),
        50 => ("Settlement currency", 0, 3, Any),
        51 => ("Billing currency", 0, 3, Any),
        52 => ("PIN block", 0, 16, Hex),
        53 => ("Security control", 0, 16, Any),
        54 => ("More amounts", 3, 240, Any),
        55 => ("Chip data", 3, 510, Any),
        56 => ("Reserved, ISO", 3, 999, Any),
        57..=60 => ("Reserved, national", 3, 999, Any),
        61..=63 => ("Reserved, private", 3, 999, Any),
        64 | 128 => ("Authentication code", 0, 16, Hex),
        66 => ("Settlement code", 0, 1, Digits),
        67 => ("Extended payment", 0, 2, Digits),
        68 => ("Receiver country", 0, 3, Digits),
        69 => ("Settlement country", 0, 3, Digits),
        70 => ("Network code", 0, 3, Digits),
        71 => ("Message number", 0, 4, Digits),
        72 => ("Last message number", 0, 4, Digits),
        73 => ("Action date", 0, 6, Digits),
        74 => ("Credits", 0, 10, Digits),
        75 => ("Credit reversals", 0, 10, Digits),
        76 => ("Debits", 0, 10, Digits),
        77 => ("Debit reversals", 0, 10, Digits),
        78 => ("Transfers", 0, 10, Digits),
        79 => ("Transfer reversals", 0, 10, Digits),
        80 => ("Inquiries", 0, 10, Digits),
        81 => ("Authorizations", 0, 10, Digits),
        82 => ("Credit proc. fees", 0, 12, Any),
        83 => ("Credit trans. fees", 0, 12, Any),
        84 => ("Debit proc. fees", 0, 12, Any),
        85 => ("Debit trans. fees", 0, 12, Any),
        86 => ("Credit amount", 0, 16, Any),
        87 => ("Credit rev. amount", 0, 16, Any),
        88 => ("Debit amount", 0, 16, Any),
        89 => ("Debit rev. amount", 0, 16, Any),
        90 => ("Original data", 0, 42, Any),
        91 => ("File update code", 0, 1, Any),
        92 => ("File security code", 0, 2, Any),
        93 => ("Response indicator", 0, 5, Any),
        94 => ("Service indicator", 0, 7, Any),
        95 => ("Replacement amounts", 0, 42, Any),
        96 => ("Security code", 0, 16, Hex),
        97 => ("Net settlement", 0, 17, Amount),
        98 => ("Payee", 0, 25, Any),
        99 => ("Settlement ID", 2, 11, Digits),
        100 => ("Receiver ID", 2, 11, Digits),
        101 => ("File name", 2, 17, Any),
        102 => ("Account 1", 2, 28, Any),
        103 => ("Account 2", 2, 28, Any),
        104 => ("Description", 3, 100, Any),
        105..=111 => ("Reserved, ISO", 3, 999, Any),
        112..=119 => ("Reserved, national", 3, 999, Any),
        120..=127 => ("Reserved, private", 3, 999, Any),
        _ => return None,
    };
    let kind = match prefix {
        2 => SizeKind::Llvar,
        3 => SizeKind::Lllvar,
        _ => SizeKind::Fixed,
    };
    Some(Rule {
        name,
        size: Size { kind, max },
        content,
    })
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    const ECHO: &[u8] = b"00550800822000000000000004000000000000000102030405030405301";
    /// Not a real card: the check digit is wrong.
    const CARD: &str = "4000001234567890";

    fn now() -> DateTime {
        date(2030, 1, 2).at(3, 4, 5, 0)
    }

    fn message(kind: &str, fields: &[(u8, &str)]) -> Message {
        let fields = fields.iter().map(|(number, value)| Field {
            number: *number,
            value: value.to_string(),
            auto: false,
        });
        Message {
            length: Length::Digits,
            kind: kind.into(),
            fields: fields.collect(),
            sizes: Sizes::new(),
        }
    }

    fn parse(bytes: &[u8]) -> Result<Message, String> {
        Message::parse(bytes, &Sizes::new())
    }

    #[test]
    fn a_new_message_is_an_echo_test() {
        assert_eq!(Message::default().encode(now()).unwrap(), ECHO);
    }

    #[test]
    fn the_second_bitmap_is_only_sent_when_needed() {
        let bytes = message("0200", &[(4, "000000000100"), (3, "010000")]).encode(now());
        assert_eq!(
            bytes.unwrap(),
            b"003802003000000000000000010000000000000100"
        );
    }

    #[test]
    fn the_length_is_written_three_ways() {
        let encode = |length| {
            let message = Message {
                length,
                ..Message::default()
            };
            message.encode(now()).unwrap()
        };
        assert_eq!(encode(Length::None), ECHO[4..]);
        assert_eq!(encode(Length::Bytes), [&[0, 55], &ECHO[4..]].concat());
        for length in [Length::None, Length::Digits, Length::Bytes] {
            assert_eq!(parse(&encode(length)).unwrap().length, length);
        }
    }

    #[test]
    fn every_field_comes_back_as_it_was_sent() {
        for number in 2..=128 {
            let Some(rule) = standard(number) else {
                assert_eq!(number, 65);
                continue;
            };
            let value = match rule.content {
                Content::Amount => format!("D{}", "7".repeat(rule.size.max - 1)),
                _ => "7".repeat(rule.size.max),
            };
            let sent = message("0200", &[(number, &value)]);
            let bytes = sent.encode(now()).unwrap();
            assert_eq!(parse(&bytes).unwrap(), sent, "{number}");
        }
    }

    #[test]
    fn values_that_do_not_fit_are_explained() {
        for (number, value, problem) in [
            (4, "100", "Field 4 (Amount) needs 12 characters, it has 3"),
            (3, "01000A", "Field 3 (Processing code) takes digits only"),
            (28, "X00060000", "with C or D in front if needed"),
            (52, "GGGGGGGGGGGGGGGG", "takes hex digits only"),
            (32, "123456789012", "takes up to 11 characters, it has 12"),
            (39, "", "is empty"),
            (43, "é", "is not ASCII"),
            (65, "1", "There is no field 65"),
        ] {
            let error = message("0200", &[(number, value)]).encode(now());
            let error = error.unwrap_err();
            assert!(error.contains(problem), "{error}");
        }
        for kind in ["", "200", "02000", "0900", "3200", "02A0"] {
            assert!(message(kind, &[]).encode(now()).is_err(), "{kind}");
        }
        let twice = message("0200", &[(39, "00"), (39, "05")]);
        assert_eq!(twice.encode(now()).unwrap_err(), "Field 39 is there twice");
    }

    #[test]
    fn fees_can_be_sent_with_and_without_a_sign() {
        for value in ["D00060000", "C00060000", "000060000"] {
            let sent = message("0220", &[(28, value)]);
            let bytes = sent.encode(now()).unwrap();
            assert_eq!(parse(&bytes).unwrap(), sent);
        }
    }

    #[test]
    fn damaged_messages_show_what_could_be_read() {
        let text = describe(&ECHO[..50], &Sizes::new(), true).unwrap();
        assert!(
            text.contains("7  Sent date and time    0102030405"),
            "{text}"
        );
        assert!(
            text.contains("ends inside field 11 (Trace number)"),
            "{text}"
        );

        let text = describe(
            b"00380200400000000000000099400000123456",
            &Sizes::new(),
            true,
        )
        .unwrap();
        assert!(text.contains("cannot have the length 99"), "{text}");
        for bytes in [&b""[..], b"hello", b"0055", &[0xFF; 100]] {
            assert!(describe(bytes, &Sizes::new(), true).is_err());
        }
    }

    #[test]
    fn any_cut_or_changed_byte_is_handled() {
        let bytes = message("0200", &[(2, CARD), (39, "00"), (102, "A-1")]);
        let bytes = bytes.encode(now()).unwrap();
        for index in 0..bytes.len() {
            let _ = describe(&bytes[..index], &Sizes::new(), true);
            for byte in [0, b'0', b'9', b'F', 0xFF] {
                let mut changed = bytes.clone();
                changed[index] = byte;
                let _ = describe(&changed, &Sizes::new(), true);
                assert_eq!(mask(&changed, &Sizes::new()).len(), bytes.len());
            }
        }
    }

    #[test]
    fn a_response_is_explained_whatever_its_length_looks_like() {
        let mut response = message("0210", &[(39, "51"), (70, "301")]);
        for (length, text) in [
            (Length::None, "None in front"),
            (Length::Digits, "4 digits in front"),
            (Length::Bytes, "2 bytes in front"),
        ] {
            response.length = length;
            let shown = describe(&response.encode(now()).unwrap(), &Sizes::new(), true).unwrap();
            assert!(shown.contains(text), "{shown}");
            assert!(shown.contains("0210  Financial response"), "{shown}");
            assert!(shown.contains("51  Not enough funds"), "{shown}");
        }
    }

    #[test]
    fn messages_that_arrive_together_are_all_shown() {
        let card = message("0210", &[(2, CARD)]).encode(now()).unwrap();
        let bytes = [ECHO, &card, b"more"].concat();
        let shown = describe(&bytes, &Sizes::new(), true).unwrap();
        assert!(shown.contains("0800  Network request"), "{shown}");
        assert!(shown.contains("0210  Financial response"), "{shown}");
        assert!(shown.contains("400000******7890"), "{shown}");
        assert!(shown.ends_with("4 more bytes follow"), "{shown}");
        assert!(
            !String::from_utf8(mask(&bytes, &Sizes::new()))
                .unwrap()
                .contains(CARD)
        );
    }

    #[test]
    fn card_data_is_hidden_until_asked_for() {
        let track = format!("{CARD}=3012");
        let fields = [(2, CARD), (4, "000000000100"), (35, &track)];
        let sent = message("0200", &fields);
        let bytes = sent.encode(now()).unwrap();

        let masked = String::from_utf8(mask(&bytes, &Sizes::new())).unwrap();
        assert_eq!(masked.len(), bytes.len());
        assert!(masked.contains("16400000******7890"), "{masked}");
        assert!(masked.contains(&"*".repeat(track.len())), "{masked}");
        assert!(
            !describe(&bytes, &Sizes::new(), true)
                .unwrap()
                .contains(CARD)
        );
        assert!(
            describe(&bytes, &Sizes::new(), false)
                .unwrap()
                .contains(CARD)
        );

        let numbers: Vec<u8> = sent.card_data().iter().map(|f| f.number).collect();
        assert_eq!(numbers, [2, 35]);
        assert!(sent.without_card_data().card_data().is_empty());
    }

    #[test]
    fn changed_lengths_are_used_to_send_and_to_read() {
        use SizeKind::*;
        let digits = "7".repeat(999);
        for (number, kind, max, value, sent) in [
            (66, Lllvar, 204, "AB", "002AB"),
            (71, Fixed, 8, "00000012", "00000012"),
            (72, Fixed, 999, &digits, &digits),
            (92, Llvar, 42, "FILE-1", "06FILE-1"),
            (
                2,
                Llvar,
                28,
                "40000012345678901234",
                "2040000012345678901234",
            ),
        ] {
            let mut request = message("0200", &[(number, value), (128, "0123456789ABCDEF")]);
            request.sizes = Sizes::from([(number, Size { kind, max })]);
            let bytes = request.encode(now()).unwrap();
            let text = String::from_utf8(bytes.clone()).unwrap();
            assert!(text.ends_with(&format!("{sent}0123456789ABCDEF")), "{text}");
            assert_eq!(Message::parse(&bytes, &request.sizes).unwrap(), request);
            let shown = describe(&bytes, &request.sizes, false).unwrap();
            assert!(shown.contains(&format!("Changed length of field {number}\n")));
            assert!(shown.contains(value), "{shown}");
        }
    }

    #[test]
    fn changed_lengths_are_checked() {
        let send = |number, size, auto| {
            let mut message = message("0200", &[(number, "123")]);
            message.fields[0].auto = auto;
            message.sizes = Sizes::from([(number, size)]);
            message.encode(now())
        };
        let size = |kind, max| Size { kind, max };
        let error = send(4, size(SizeKind::Fixed, 5), false).unwrap_err();
        assert_eq!(error, "Field 4 (Amount) needs 5 characters, it has 3");
        let error = send(11, size(SizeKind::Fixed, 8), true).unwrap_err();
        assert!(error.contains("it has 6. Turn off Auto"), "{error}");
        // Lengths that cannot be written are ignored, whoever edited the file.
        for size in [size(SizeKind::Llvar, 100), size(SizeKind::Fixed, 0)] {
            let error = send(4, size, false).unwrap_err();
            assert!(error.contains("needs 12 characters"), "{error}");
        }
    }

    #[test]
    fn card_data_stays_hidden_when_the_message_cannot_be_read() {
        let mut sent = message("0200", &[(2, CARD), (4, "00000100"), (35, CARD)]);
        let fixed = |max| Size {
            kind: SizeKind::Fixed,
            max,
        };
        sent.sizes = Sizes::from([(4, fixed(8))]);
        let bytes = sent.encode(now()).unwrap();
        let hidden = |sizes| String::from_utf8(mask(&bytes, sizes)).unwrap();
        assert!(hidden(&sent.sizes).contains("00000100"));
        assert!(!hidden(&sent.sizes).contains(CARD));
        assert!(!hidden(&Sizes::new()).contains(CARD));
    }

    #[test]
    fn clock_fields_stay_clock_fields_after_editing_as_text() {
        let parsed = parse(ECHO).unwrap();
        assert_eq!(parsed.fields[1].value, "030405");
        let restored = parsed.with_clock_of(&Message::default());
        let later = date(2031, 12, 30).at(23, 59, 58, 0);
        assert_eq!(restored.encode(later), Message::default().encode(later));
    }
}
