//! The messages of the Android TV Remote protocol, version 2, as far as telka uses them.
//!
//! Both ports carry protobuf messages, each after its length as a varint. The field numbers are
//! those of `polo.proto` (pairing) and `remotemessage.proto` (commands) in
//! <https://github.com/tronikos/androidtvremote2>. There are few messages, all flat, so they are
//! read and written by hand instead of with generated code.

use sha2::{Digest, Sha256};

/// No message of the service comes near this. A larger length means the stream is out of step.
const MAX_MESSAGE: usize = 256 * 1024;

/// What the client can do and wants to be told. Bits of `RemoteConfigure.code1`.
pub mod feature {
    pub const PING: u64 = 1;
    pub const KEY: u64 = 1 << 1;
    /// Text fields and the app in front.
    pub const IME: u64 = 1 << 2;
    pub const POWER: u64 = 1 << 5;
    pub const VOLUME: u64 = 1 << 6;
    pub const APP_LINK: u64 = 1 << 9;
    pub const WANTED: u64 = PING | KEY | IME | POWER | VOLUME | APP_LINK;
}

/// `RemoteDirection`. A long press is a start and an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Start = 1,
    End = 2,
    Short = 3,
}

// Writing

#[derive(Default)]
struct Message(Vec<u8>);

impl Message {
    fn number(mut self, field: u32, value: u64) -> Self {
        varint(&mut self.0, u64::from(field) << 3);
        varint(&mut self.0, value);
        self
    }

    fn bytes(mut self, field: u32, value: &[u8]) -> Self {
        varint(&mut self.0, u64::from(field) << 3 | 2);
        varint(&mut self.0, value.len() as u64);
        self.0.extend_from_slice(value);
        self
    }

    fn message(self, field: u32, value: Self) -> Self {
        self.bytes(field, &value.0)
    }

    /// With the length in front, ready to send.
    fn framed(self) -> Vec<u8> {
        let mut frame = Vec::with_capacity(self.0.len() + 3);
        varint(&mut frame, self.0.len() as u64);
        frame.extend(self.0);
        frame
    }
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

// Reading

#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

#[derive(Debug, Clone, Copy)]
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// The fields of a message, looked up by number.
struct Fields<'a>(Vec<(u32, Value<'a>)>);

impl<'a> Fields<'a> {
    fn parse(mut data: &'a [u8]) -> Result<Self, Malformed> {
        let mut fields = Vec::new();
        while !data.is_empty() {
            let key = take_varint(&mut data)?.ok_or(Malformed)?;
            let field = u32::try_from(key >> 3).map_err(|_| Malformed)?;
            let value = match key & 7 {
                0 => Value::Number(take_varint(&mut data)?.ok_or(Malformed)?),
                2 => {
                    let length = take_varint(&mut data)?.ok_or(Malformed)?;
                    let length = usize::try_from(length).map_err(|_| Malformed)?;
                    Value::Bytes(take(&mut data, length)?)
                }
                // Fixed-size numbers. None of the known fields is one.
                1 => {
                    take(&mut data, 8)?;
                    continue;
                }
                5 => {
                    take(&mut data, 4)?;
                    continue;
                }
                _ => return Err(Malformed),
            };
            fields.push((field, value));
        }
        Ok(Self(fields))
    }

    /// The last one counts, as protobuf demands.
    fn find(&self, field: u32) -> Option<Value<'a>> {
        let mut found = self.0.iter().rev();
        found.find(|(number, _)| *number == field).map(|(_, v)| *v)
    }

    /// Zero if it is missing, which is how zero is sent.
    fn number(&self, field: u32) -> u64 {
        match self.find(field) {
            Some(Value::Number(number)) => number,
            _ => 0,
        }
    }

    fn text(&self, field: u32) -> String {
        match self.find(field) {
            Some(Value::Bytes(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
            _ => String::new(),
        }
    }

    fn message(&self, field: u32) -> Result<Option<Fields<'a>>, Malformed> {
        match self.find(field) {
            Some(Value::Bytes(bytes)) => Self::parse(bytes).map(Some),
            _ => Ok(None),
        }
    }

    fn has(&self, field: u32) -> bool {
        self.find(field).is_some()
    }
}

fn take<'a>(data: &mut &'a [u8], length: usize) -> Result<&'a [u8], Malformed> {
    let (taken, rest) = data.split_at_checked(length).ok_or(Malformed)?;
    *data = rest;
    Ok(taken)
}

/// `None` if the data ends within the number.
fn take_varint(data: &mut &[u8]) -> Result<Option<u64>, Malformed> {
    let mut value = 0;
    for (index, byte) in data.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            *data = &data[index + 1..];
            return Ok(Some(value));
        }
    }
    if data.len() < 10 {
        Ok(None)
    } else {
        Err(Malformed)
    }
}

/// Cuts a stream into messages, however it arrives.
#[derive(Default)]
pub struct Frames(Vec<u8>);

impl Frames {
    pub fn push(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }

    /// The next whole message, if there is one.
    pub fn next(&mut self) -> Result<Option<Vec<u8>>, Malformed> {
        let mut rest = &self.0[..];
        let Some(length) = take_varint(&mut rest)? else {
            return Ok(None);
        };
        let length = usize::try_from(length).map_err(|_| Malformed)?;
        if length > MAX_MESSAGE {
            return Err(Malformed);
        }
        if rest.len() < length {
            return Ok(None);
        }
        let start = self.0.len() - rest.len();
        let message = self.0[start..start + length].to_vec();
        self.0.drain(..start + length);
        Ok(Some(message))
    }
}

// Pairing: `OuterMessage` in polo.proto

const STATUS_OK: u64 = 200;
const STATUS_BAD_SECRET: u64 = 402;
const HEXADECIMAL: u64 = 3;
const ROLE_INPUT: u64 = 1;
/// Digits of the code.
pub const CODE_LENGTH: usize = 6;

#[derive(Debug, PartialEq, Eq)]
pub enum PairingAnswer {
    RequestAccepted,
    Options,
    /// The code is on the screen now.
    Configured,
    SecretAccepted,
    BadSecret,
    /// Any other status, or something unknown.
    Failed(u64),
}

impl PairingAnswer {
    pub fn parse(message: &[u8]) -> Result<Self, Malformed> {
        let message = Fields::parse(message)?;
        Ok(match message.number(2) {
            STATUS_OK if message.has(11) => Self::RequestAccepted,
            STATUS_OK if message.has(20) => Self::Options,
            STATUS_OK if message.has(31) => Self::Configured,
            STATUS_OK if message.has(41) => Self::SecretAccepted,
            STATUS_BAD_SECRET => Self::BadSecret,
            status => Self::Failed(status),
        })
    }
}

fn outer(field: u32, content: Message) -> Vec<u8> {
    let envelope = Message::default().number(1, 2).number(2, STATUS_OK);
    envelope.message(field, content).framed()
}

pub fn pairing_request(client: &str) -> Vec<u8> {
    let request = Message::default().bytes(1, b"atvremote");
    outer(10, request.bytes(2, client.as_bytes()))
}

fn encoding() -> Message {
    Message::default()
        .number(1, HEXADECIMAL)
        .number(2, CODE_LENGTH as u64)
}

pub fn pairing_options() -> Vec<u8> {
    let options = Message::default().message(1, encoding());
    outer(20, options.number(3, ROLE_INPUT))
}

pub fn pairing_configuration() -> Vec<u8> {
    let configuration = Message::default().message(1, encoding());
    outer(30, configuration.number(2, ROLE_INPUT))
}

pub fn pairing_secret(secret: &[u8; 32]) -> Vec<u8> {
    outer(40, Message::default().bytes(1, secret))
}

/// What proves to the TV that the code was read from its screen. The keys are the modulus and the
/// exponent of either certificate, one after the other. The first two digits of the code only
/// check the others, so most typing errors are noticed here. `None` if the code is wrong.
pub fn secret(client_key: &[u8], server_key: &[u8], code: &str) -> Option<[u8; 32]> {
    if code.len() != CODE_LENGTH || !code.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let code = u32::from_str_radix(code, 16).ok()?.to_be_bytes();
    let mut hash = Sha256::new();
    hash.update(client_key);
    hash.update(server_key);
    hash.update(&code[2..]);
    let hash: [u8; 32] = hash.finalize().into();
    (hash[0] == code[1]).then_some(hash)
}

// Commands: `RemoteMessage` in remotemessage.proto

/// A text field that has the focus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextField {
    pub counter: u64,
    pub label: String,
}

impl TextField {
    fn parse(status: &Fields) -> Self {
        Self {
            counter: status.number(1),
            label: status.text(6),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RemoteEvent {
    /// The features of the TV. It waits for ours.
    Configure(u64),
    SetActive,
    Ping(u64),
    /// Whether the TV is on.
    Power(bool),
    Volume {
        level: u64,
        max: u64,
        muted: bool,
    },
    /// Another app or field has the focus.
    Focus {
        app: String,
        counter: u64,
        field: TextField,
    },
    FieldShown(TextField),
    /// The text was edited on the TV.
    Edited {
        counter: u64,
        field_counter: u64,
    },
    Error,
    Other,
}

impl RemoteEvent {
    pub fn parse(message: &[u8]) -> Result<Self, Malformed> {
        let message = Fields::parse(message)?;
        Ok(if let Some(configure) = message.message(1)? {
            Self::Configure(configure.number(1))
        } else if message.has(2) {
            Self::SetActive
        } else if message.has(3) {
            Self::Error
        } else if let Some(ping) = message.message(8)? {
            Self::Ping(ping.number(1))
        } else if let Some(focus) = message.message(20)? {
            let app = focus.message(1)?.unwrap_or(Fields(Vec::new()));
            let field = focus.message(2)?;
            Self::Focus {
                app: app.text(12),
                counter: app.number(1),
                field: field.as_ref().map(TextField::parse).unwrap_or_default(),
            }
        } else if let Some(edit) = message.message(21)? {
            Self::Edited {
                counter: edit.number(1),
                field_counter: edit.number(2),
            }
        } else if let Some(shown) = message.message(22)? {
            match shown.message(2)? {
                Some(field) => Self::FieldShown(TextField::parse(&field)),
                None => Self::Other,
            }
        } else if let Some(start) = message.message(40)? {
            Self::Power(start.number(1) != 0)
        } else if let Some(volume) = message.message(50)? {
            Self::Volume {
                level: volume.number(7),
                max: volume.number(6),
                muted: volume.number(8) != 0,
            }
        } else {
            Self::Other
        })
    }
}

pub fn configure(features: u64) -> Vec<u8> {
    let device = Message::default()
        .number(3, 1)
        .bytes(4, b"1")
        .bytes(5, b"atvremote")
        .bytes(6, b"1.0.0");
    let configure = Message::default().number(1, features).message(2, device);
    Message::default().message(1, configure).framed()
}

pub fn set_active(features: u64) -> Vec<u8> {
    let active = Message::default().number(1, features);
    Message::default().message(2, active).framed()
}

pub fn pong(value: u64) -> Vec<u8> {
    let pong = Message::default().number(1, value);
    Message::default().message(9, pong).framed()
}

/// `code` is one of Android's key codes.
pub fn key(code: u32, direction: Direction) -> Vec<u8> {
    let key = Message::default().number(1, code.into());
    let key = key.number(2, direction as u64);
    Message::default().message(10, key).framed()
}

/// Inserts text at the cursor and leaves the cursor after it.
pub fn insert(counter: u64, field_counter: u64, text: &str) -> Vec<u8> {
    // Java counts UTF-16 units.
    let end = text.encode_utf16().count() as u64;
    let object = Message::default().number(1, end).number(2, end);
    let edit = Message::default().number(1, 1);
    let edit = edit.message(2, object.bytes(3, text.as_bytes()));
    let mut batch = Message::default();
    for (field, counter) in [(1, counter), (2, field_counter)] {
        if counter != 0 {
            batch = batch.number(field, counter);
        }
    }
    let batch = batch.message(3, edit);
    Message::default().message(21, batch).framed()
}
