//! Where the API key is kept: the operating system's credential store (Windows Credential
//! Manager), rather than in plain text in `config.json`.

use anyhow::{Result, anyhow};

/// The credentials' names. On Windows the store names them `api_key.DDLCDesktop`,
/// `gemini_key.DDLCDesktop` and so on; the uninstaller deletes them under those names.
const SERVICE: &str = "DDLCDesktop";
pub const API_KEY: &str = "api_key";
pub const GEMINI_KEY: &str = "gemini_key";
pub const GROQ_KEY: &str = "groq_key";

/// Somewhere to keep one secret.
pub trait SecretStore {
    /// The secret, or `None` if none is stored.
    fn get(&self) -> Result<Option<String>>;
    fn set(&self, value: &str) -> Result<()>;
    /// Removes the secret. Not an error if there is none.
    fn delete(&self) -> Result<()>;
}

/// The OS credential store. Every call fails on platforms without one, which makes the
/// API key stay in `config.json` there.
pub struct Keyring {
    entry: Option<keyring_core::Entry>,
}

impl Keyring {
    /// The store for the credential called `name`.
    pub fn new(name: &str) -> Self {
        let entry = match Self::open(name) {
            Ok(entry) => Some(entry),
            Err(e) => {
                log::warn!("Credential store unavailable: {e}");
                None
            }
        };
        Self { entry }
    }

    #[cfg(windows)]
    fn open(name: &str) -> Result<keyring_core::Entry> {
        let store: std::sync::Arc<keyring_core::CredentialStore> =
            windows_native_keyring_store::Store::new()?;
        Ok(keyring_core::Entry::new_in_store(&store, SERVICE, name)?)
    }

    #[cfg(not(windows))]
    fn open(name: &str) -> Result<keyring_core::Entry> {
        let _ = (SERVICE, name);
        Err(anyhow!("not supported on this platform"))
    }

    fn entry(&self) -> Result<&keyring_core::Entry> {
        self.entry
            .as_ref()
            .ok_or_else(|| anyhow!("no credential store"))
    }
}

impl SecretStore for Keyring {
    fn get(&self) -> Result<Option<String>> {
        match self.entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, value: &str) -> Result<()> {
        Ok(self.entry()?.set_password(value)?)
    }

    fn delete(&self) -> Result<()> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// In-memory stores for tests.
#[cfg(test)]
pub mod testing {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Shares its contents between clones, so a test can look inside.
    #[derive(Clone, Default)]
    pub struct MemorySecrets(pub Arc<Mutex<Option<String>>>);

    impl SecretStore for MemorySecrets {
        fn get(&self) -> Result<Option<String>> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn set(&self, value: &str) -> Result<()> {
            *self.0.lock().unwrap() = Some(value.to_string());
            Ok(())
        }
        fn delete(&self) -> Result<()> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    /// A store that is never available.
    pub struct BrokenSecrets;

    impl SecretStore for BrokenSecrets {
        fn get(&self) -> Result<Option<String>> {
            Err(anyhow!("broken"))
        }
        fn set(&self, _: &str) -> Result<()> {
            Err(anyhow!("broken"))
        }
        fn delete(&self) -> Result<()> {
            Err(anyhow!("broken"))
        }
    }
}
