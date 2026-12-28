use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// Only ASCII characters, so every character is one byte.
    #[default]
    Ascii,
    /// Any characters, sent as UTF-8.
    Text,
    Hex,
}

impl Format {
    pub fn decode(self, input: &str) -> Result<Vec<u8>, String> {
        match self {
            Format::Ascii => decode_ascii(input),
            Format::Text => decode_text(input),
            Format::Hex => decode_hex(input),
        }
    }

    pub fn encode(self, bytes: &[u8]) -> String {
        match self {
            Format::Ascii => encode_text(bytes, |c| !c.is_ascii()),
            Format::Text => encode_text(bytes, is_invisible),
            Format::Hex => encode_hex(bytes),
        }
    }

    /// Rewrites `input` in another format without changing its bytes.
    pub fn convert(self, to: Format, input: &str) -> Result<String, String> {
        // Text allows everything that ASCII does, and also what ASCII refuses.
        if self == Format::Ascii && to == Format::Text {
            return Ok(input.into());
        }
        Ok(to.encode(&self.decode(input)?))
    }
}

fn decode_ascii(input: &str) -> Result<Vec<u8>, String> {
    if let Some((index, c)) = input.chars().enumerate().find(|(_, c)| !c.is_ascii()) {
        return Err(format!(
            "Character {} (U+{:04X}) is not ASCII. Remove it, or choose Text to send it as UTF-8",
            index + 1,
            c as u32
        ));
    }
    decode_text(input)
}

fn decode_text(input: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            continue;
        }
        match chars.next() {
            Some('n') => bytes.push(b'\n'),
            Some('r') => bytes.push(b'\r'),
            Some('t') => bytes.push(b'\t'),
            Some('0') => bytes.push(0),
            Some('\\') => bytes.push(b'\\'),
            Some('x') => {
                let digits: String = chars.by_ref().take(2).collect();
                let byte = decode_hex(&digits).ok().filter(|b| b.len() == 1);
                bytes.extend(byte.ok_or("Write \\x with two hex digits, such as \\x1F")?);
            }
            Some(other) => {
                return Err(format!(
                    "\\{other} has no meaning. Write \\\\ for a backslash"
                ));
            }
            None => return Err("Write \\\\ for a backslash at the end".into()),
        }
    }
    Ok(bytes)
}

/// The result can be read back with `decode_text`. Control characters, and
/// those that `escape` picks, are written as escapes.
fn encode_text(bytes: &[u8], escape: impl Fn(char) -> bool) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\n' => text.push('\n'),
                '\r' => text.push_str("\\r"),
                '\t' => text.push_str("\\t"),
                '\\' => text.push_str("\\\\"),
                c if c.is_control() || escape(c) => {
                    push_escaped(&mut text, c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                c => text.push(c),
            }
        }
        push_escaped(&mut text, chunk.invalid());
    }
    text
}

fn push_escaped(text: &mut String, bytes: &[u8]) {
    for byte in bytes {
        text.push_str(&format!("\\x{byte:02X}"));
    }
}

/// Characters that cannot be seen or that reorder the text around them.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
}

fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    let mut digits = Vec::with_capacity(input.len());
    for c in input.chars().filter(|c| !c.is_whitespace()) {
        let digit = c
            .to_digit(16)
            .ok_or_else(|| format!("{c} is not a hex digit"))?;
        digits.push(digit as u8);
    }
    if digits.len() % 2 != 0 {
        return Err("Write two hex digits for every byte".into());
    }
    Ok(digits
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair[1])
        .collect())
}

fn encode_hex(bytes: &[u8]) -> String {
    let pairs: Vec<String> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    pairs.join(" ")
}

/// Offset, 8 bytes in hex and the same bytes as ASCII on each line.
pub fn hex_dump(bytes: &[u8]) -> String {
    let lines: Vec<String> = bytes
        .chunks(8)
        .enumerate()
        .map(|(row, chunk)| {
            let ascii: String = chunk
                .iter()
                .map(|&b| {
                    if (0x20..0x7F).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            format!("{:06X}  {:<23}  {ascii}", row * 8, encode_hex(chunk))
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_escapes_become_bytes() {
        let bytes = Format::Text.decode("A\\r\\n\\x1F\\0\\\\é").unwrap();
        assert_eq!(bytes, b"A\r\n\x1F\0\\\xC3\xA9");
    }

    #[test]
    fn wrong_escapes_are_explained() {
        for input in ["\\q", "\\x1", "\\xZZ", "end\\"] {
            assert!(Format::Text.decode(input).is_err(), "{input}");
        }
    }

    #[test]
    fn every_byte_survives_both_formats() {
        let mut bytes: Vec<u8> = (0..=255).collect();
        bytes.extend("नेपाल \u{202E}reversed\u{200B}".as_bytes());
        for format in [Format::Ascii, Format::Text, Format::Hex] {
            assert_eq!(format.decode(&format.encode(&bytes)).unwrap(), bytes);
        }
    }

    #[test]
    fn ascii_sends_one_byte_for_each_character() {
        let printable: String = (' '..='~').filter(|c| *c != '\\').collect();
        let bytes = Format::Ascii.decode(&printable).unwrap();
        assert_eq!(bytes, printable.as_bytes());
        assert_eq!(bytes.len(), printable.chars().count());
    }

    #[test]
    fn ascii_points_at_the_character_it_refuses() {
        let error = Format::Ascii.decode("0800\u{A0}82").unwrap_err();
        assert!(error.starts_with("Character 5 (U+00A0)"), "{error}");
        assert_eq!(Format::Ascii.encode("é".as_bytes()), "\\xC3\\xA9");
    }

    #[test]
    fn changing_the_format_keeps_the_bytes() {
        use Format::*;
        assert_eq!(Ascii.convert(Text, "né").unwrap(), "né");
        assert_eq!(Text.convert(Ascii, "né").unwrap(), "n\\xC3\\xA9");
        assert_eq!(Ascii.convert(Hex, "Hi\\n").unwrap(), "48 69 0A");
        assert_eq!(Hex.convert(Ascii, "48 69 0A").unwrap(), "Hi\n");
    }

    #[test]
    fn received_text_cannot_hide_or_reorder_characters() {
        let text = Format::Text.encode("a\u{202E}b\u{1B}[2J".as_bytes());
        assert_eq!(text, "a\\xE2\\x80\\xAEb\\x1B[2J");
    }

    #[test]
    fn hex_allows_spaces_and_explains_mistakes() {
        assert_eq!(Format::Hex.decode("48 65\n6c").unwrap(), b"Hel");
        assert!(Format::Hex.decode("4").is_err());
        assert!(Format::Hex.decode("4g").is_err());
    }

    #[test]
    fn hex_dump_lines_up() {
        let dump = hex_dump(b"01234567\n");
        let lines: Vec<&str> = dump.lines().collect();
        assert!(lines[0].ends_with("  01234567"));
        assert_eq!(lines[1].find("  ."), Some(31));
    }
}
