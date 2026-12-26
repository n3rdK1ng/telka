//! TLS through `SecureLink.java`, which also checks the service's key.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use jni::objects::{JByteArray, JString};
use jni::refs::{Global, LoaderContext};
use jni::sys::jint;
use jni::{Env, JavaVM, bind_java_type};

use super::{Connector, Failure, Link, Trust, targets};
use crate::config::Relay;
use crate::remote::android::own_address;

/// Less than [`super::PATIENCE`], so that whoever waits hears what is wrong.
const CONNECT_MS: jint = 2000;

bind_java_type! {
    SecureLink => "dev.telka.SecureLink",
    constructors {
        fn new(directory: JString, relay: JString),
    },
    methods {
        fn open(host: JString, port: jint, connect_ms: jint, silence_ms: jint, pin: jbyte[], pairing: jboolean) -> JString,
        fn refused() -> jboolean,
        fn reached() -> jboolean,
        fn client_key() -> jbyte[],
        fn server_key() -> jbyte[],
        fn server_public_key() -> jbyte[],
        fn read() -> jbyte[],
        fn write(bytes: jbyte[]) -> JString,
        fn close(),
    },
}

fn call<T>(f: impl FnOnce(&mut Env) -> jni::errors::Result<T>) -> Result<T, Failure> {
    JavaVM::singleton()
        .and_then(|vm| vm.attach_current_thread(f))
        .map_err(|e| Failure::Lost(e.to_string()))
}

/// Finds the service on this TV, or through the relay. Keeps telka's certificate for it in
/// `directory`.
pub struct AndroidConnector {
    directory: PathBuf,
    relay: Option<Relay>,
}

impl AndroidConnector {
    /// Must be called on the thread of `android_main`: others cannot find the app's classes, but
    /// may use what has been looked up here.
    pub fn new(
        env: &mut Env,
        directory: PathBuf,
        relay: Option<Relay>,
    ) -> jni::errors::Result<Self> {
        SecureLinkAPI::get(env, &LoaderContext::None)?;
        Ok(Self { directory, relay })
    }
}

impl Connector for AndroidConnector {
    fn connect(
        &self,
        port: u16,
        silence: Duration,
        trust: Trust<'_>,
    ) -> Result<Arc<dyn Link>, Failure> {
        let (pin, pairing) = match trust {
            Trust::Pairing => (&[][..], true),
            Trust::Pinned(pin) => (pin, false),
        };
        let relay = self.relay.as_ref().filter(|_| !pairing);
        let mut failure = Failure::Lost("no address".into());
        for (host, port) in targets(port, trust, relay, own_address()) {
            let link = call(|env| {
                let directory = JString::new(env, self.directory.to_string_lossy())?;
                let relay = JString::new(env, relay.map_or("", |relay| &relay.host))?;
                let link = SecureLink::new(env, directory, relay)?;
                env.new_global_ref(link)
            })?;
            let (error, refused, reached) = call(|env| {
                let host = JString::new(env, &host)?;
                let pin = env.byte_array_from_slice(pin)?;
                let silence = silence.as_millis() as jint;
                let error = link
                    .open(env, host, port.into(), CONNECT_MS, silence, pin, pairing)?
                    .try_to_string(env)?;
                Ok((error, link.refused(env)?, link.reached(env)?))
            })?;
            if error.is_empty() {
                return Ok(Arc::new(AndroidLink(link)));
            }
            if let Some(relay) = relay.filter(|_| !reached) {
                let relay = relay.to_string();
                return Err(Failure::NoRelay { relay, error });
            }
            let error = format!("{host}:{port}: {error}");
            if refused {
                return Err(Failure::Refused(error));
            }
            failure = Failure::Lost(error);
        }
        Err(failure)
    }
}

struct AndroidLink(Global<SecureLink<'static>>);

impl AndroidLink {
    fn bytes(
        &self,
        f: impl for<'e> FnOnce(&mut Env<'e>, &SecureLink) -> jni::errors::Result<JByteArray<'e>>,
    ) -> Result<Vec<u8>, Failure> {
        call(|env| {
            let bytes = f(env, self.0.as_ref())?;
            env.convert_byte_array(bytes)
        })
    }
}

impl Link for AndroidLink {
    fn read(&self) -> Result<Vec<u8>, Failure> {
        let bytes = self.bytes(|env, link| link.read(env))?;
        if bytes.is_empty() && call(|env| self.0.refused(env))? {
            return Err(Failure::Refused("the service broke off TLS".into()));
        }
        Ok(bytes)
    }

    fn write(&self, bytes: &[u8]) -> Result<(), Failure> {
        let error = call(|env| {
            let bytes = env.byte_array_from_slice(bytes)?;
            self.0.write(env, bytes)?.try_to_string(env)
        })?;
        error.is_empty().then_some(()).ok_or(Failure::Lost(error))
    }

    fn close(&self) {
        let _ = call(|env| self.0.close(env));
    }

    fn client_key(&self) -> Result<Vec<u8>, Failure> {
        self.bytes(|env, link| link.client_key(env))
    }

    fn server_key(&self) -> Result<Vec<u8>, Failure> {
        self.bytes(|env, link| link.server_key(env))
    }

    fn server_pin(&self) -> Result<Vec<u8>, Failure> {
        self.bytes(|env, link| link.server_public_key(env))
    }
}
