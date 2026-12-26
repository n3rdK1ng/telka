//! Who may use the remote: devices on the local network that have typed a code shown on the TV.

use std::fs::File;
use std::io::Read;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::catalog::save;

pub const CODE_LIFETIME: Duration = Duration::from_secs(120);
const TRIES: u32 = 5;
/// After too many wrong codes. Guessing one in a million at this rate takes months.
const LOCKOUT: Duration = Duration::from_secs(60);
/// The oldest is dropped beyond this.
const MAX_DEVICES: usize = 16;

/// Whether an address belongs to a home network, or to this device itself.
pub fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local(v4.into()),
            None => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
        },
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Devices {
    tokens: Vec<String>,
}

struct Pairing {
    code: String,
    expires: Instant,
    tries_left: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    WrongCode,
    /// The code ran out, or was guessed wrong too often.
    NoCode,
    LockedOut,
    CannotSave(String),
}

pub struct Auth {
    file: PathBuf,
    devices: Devices,
    pairing: Option<Pairing>,
    locked_until: Option<Instant>,
}

impl Auth {
    pub fn load(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        Self {
            devices: toml::from_str(&text).unwrap_or_default(),
            file,
            pairing: None,
            locked_until: None,
        }
    }

    pub fn has_devices(&self) -> bool {
        !self.devices.tokens.is_empty()
    }

    pub fn accepts(&self, token: &str) -> bool {
        // Looks at every token in full, so that timing says nothing about them.
        let matches = |known: &String| {
            known.len() == token.len()
                && known
                    .bytes()
                    .zip(token.bytes())
                    .fold(0, |diff, (a, b)| diff | (a ^ b))
                    == 0
        };
        self.devices.tokens.iter().filter(|t| matches(t)).count() > 0
    }

    /// The code to show on the TV and how long it is still valid. Asking again gives the same code.
    pub fn start_pairing(&mut self, now: Instant) -> Result<(String, Duration), Refusal> {
        if self.locked_until.is_some_and(|until| now < until) {
            return Err(Refusal::LockedOut);
        }
        if let Some(pairing) = self.pairing.as_ref().filter(|p| now < p.expires) {
            return Ok((pairing.code.clone(), pairing.expires - now));
        }
        let number = u32::from_le_bytes(random().map_err(Refusal::CannotSave)?);
        let code = format!("{:06}", number % 1_000_000);
        self.pairing = Some(Pairing {
            code: code.clone(),
            expires: now + CODE_LIFETIME,
            tries_left: TRIES,
        });
        Ok((code, CODE_LIFETIME))
    }

    /// Whether a code is on the TV that no longer works.
    pub fn code_expired(&self, now: Instant) -> bool {
        self.pairing.as_ref().is_none_or(|p| now >= p.expires)
    }

    /// Exchanges the code for a token.
    pub fn finish_pairing(&mut self, code: &str, now: Instant) -> Result<String, Refusal> {
        let Some(pairing) = self.pairing.as_mut().filter(|p| now < p.expires) else {
            return Err(Refusal::NoCode);
        };
        if pairing.code != code {
            pairing.tries_left -= 1;
            if pairing.tries_left == 0 {
                self.pairing = None;
                self.locked_until = Some(now + LOCKOUT);
                return Err(Refusal::LockedOut);
            }
            return Err(Refusal::WrongCode);
        }
        let bytes: [u8; 32] = random().map_err(Refusal::CannotSave)?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        self.pairing = None;
        self.devices.tokens.push(token.clone());
        if self.devices.tokens.len() > MAX_DEVICES {
            self.devices.tokens.remove(0);
        }
        save(&self.file, &self.devices).map_err(Refusal::CannotSave)?;
        Ok(token)
    }

    pub fn forget(&mut self, token: &str) -> Result<(), String> {
        self.devices.tokens.retain(|known| known != token);
        save(&self.file, &self.devices)
    }
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| format!("No random numbers: {e}"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth() -> (Auth, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Auth::load(dir.path().join("devices.toml")), dir)
    }

    fn wrong(code: &str) -> &'static str {
        if code == "000000" { "000001" } else { "000000" }
    }

    #[test]
    fn only_home_networks_are_local() {
        for address in [
            "192.168.0.10",
            "10.1.2.3",
            "172.16.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.0.10",
        ] {
            assert!(is_local(address.parse().unwrap()), "{address}");
        }
        for address in [
            "8.8.8.8",
            "172.32.0.1",
            "100.64.0.1",
            "0.0.0.0",
            "2001:4860::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_local(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn a_code_buys_one_token_that_survives_a_restart() {
        let (mut auth, _dir) = auth();
        let now = Instant::now();
        let (code, _) = auth.start_pairing(now).unwrap();
        assert_eq!(code.len(), 6);
        assert_eq!(auth.start_pairing(now).unwrap().0, code);
        let token = auth.finish_pairing(&code, now).unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(auth.finish_pairing(&code, now), Err(Refusal::NoCode));

        let mut auth = Auth::load(auth.file.clone());
        assert!(auth.accepts(&token));
        assert!(!auth.accepts(""));
        assert!(!auth.accepts(&token[1..]));
        assert!(!auth.accepts(&"0".repeat(64)));
        auth.forget(&token).unwrap();
        assert!(!Auth::load(auth.file.clone()).has_devices());
    }

    #[test]
    fn codes_expire() {
        let (mut auth, _dir) = auth();
        let now = Instant::now();
        let (code, _) = auth.start_pairing(now).unwrap();
        let later = now + CODE_LIFETIME;
        assert!(!auth.code_expired(now));
        assert!(auth.code_expired(later));
        assert_eq!(auth.finish_pairing(&code, later), Err(Refusal::NoCode));
    }

    #[test]
    fn guessing_locks_pairing_for_a_while() {
        let (mut auth, _dir) = auth();
        let now = Instant::now();
        let (code, _) = auth.start_pairing(now).unwrap();
        for _ in 1..TRIES {
            let result = auth.finish_pairing(wrong(&code), now);
            assert_eq!(result, Err(Refusal::WrongCode));
        }
        let result = auth.finish_pairing(wrong(&code), now);
        assert_eq!(result, Err(Refusal::LockedOut));
        assert_eq!(auth.finish_pairing(&code, now), Err(Refusal::NoCode));
        assert_eq!(auth.start_pairing(now), Err(Refusal::LockedOut));
        assert!(auth.start_pairing(now + LOCKOUT).is_ok());
    }
}
