//! The secret that shows a connection really is our app on a tablet we set up.
//!
//! `adb reverse` lets every app on the tablet reach our port, and every user of
//! this computer can reach it too. So each time a tablet is set up it is given a
//! new random key, which only adb can deliver (see the app's KeyReceiver), and
//! a connection without a current key is turned away.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The keys of the tablets that are here now.
#[derive(Default)]
pub struct Keys {
    by_serial: Mutex<HashMap<String, String>>,
    /// A connection was turned away: the tablets should be sent their keys again.
    pub rejected: AtomicBool,
}

impl Keys {
    /// A new key for a tablet that has just appeared. Replaces any older one, so
    /// a key another app may have caught while the cable was out is useless.
    pub fn renew(&self, serial: &str) -> Result<String, String> {
        let key = random().map_err(|e| format!("could not make a key: {e}"))?;
        self.map().insert(serial.to_string(), key.clone());
        Ok(key)
    }

    pub fn get(&self, serial: &str) -> Option<String> {
        self.map().get(serial).cloned()
    }

    /// Forgets the keys of tablets that have gone.
    pub fn keep(&self, present: &HashSet<String>) {
        self.map().retain(|serial, _| present.contains(serial));
    }

    /// Whether the tablet's settings text carries a current key.
    pub fn accepts(&self, prefs: &str) -> bool {
        let given = prefs.lines().find_map(|l| l.strip_prefix("key=")).unwrap_or("").as_bytes();
        // Compares every byte, so timing says nothing about how close a guess was.
        let same = |key: &String| {
            key.len() == given.len() && key.bytes().zip(given).fold(0, |d, (a, b)| d | (a ^ b)) == 0
        };
        let ok = self.map().values().any(same);
        if !ok {
            self.rejected.store(true, Ordering::Relaxed);
        }
        ok
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.by_serial.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 128 random bits as hex.
fn random() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_current_key_is_accepted() {
        let keys = Keys::default();
        assert!(!keys.accepts("mode=\n"));
        assert!(!keys.accepts("key=\n"));
        let old = keys.renew("A").unwrap();
        let new = keys.renew("A").unwrap();
        assert_eq!(new.len(), 32);
        assert!(keys.accepts(&format!("mode=\nkey={new}\n")));
        assert!(!keys.accepts(&format!("key={old}\n")));
        assert!(!keys.accepts(&format!("key={}\n", &new[1..])));
        keys.keep(&HashSet::new());
        assert!(!keys.accepts(&format!("key={new}\n")));
    }
}
