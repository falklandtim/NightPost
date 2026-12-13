//! Sender logos, for the phone: the desktop's lookup
//! (`nightpost_core::sender_logo`), BIMI then the website's icon, cached
//! in the app's Caches folder.
//!
//! Photos of people come from the phone's own Contacts, which the app
//! reads itself; it asks here only for the rest.

use super::*;

/// A sender's logo, as a square PNG.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SenderLogo {
    pub png: Vec<u8>,
    /// Fills the whole circle (a BIMI logo). Otherwise it's a site icon,
    /// drawn smaller on a white disc, as on the desktop.
    pub fill: bool,
}

#[uniffi::export]
impl Mail {
    /// The company logo for `email`, or `None` for the letter. Personal
    /// addresses (gmail.com, icloud.com…) and made-up ones (the demo's)
    /// never get one. **Blocks on the network** the first time a domain
    /// is seen, so call it off the main thread; after that it reads the
    /// cache (a month for a logo, a week for none).
    pub fn sender_logo(&self, email: String) -> Option<SenderLogo> {
        let cache = nightpost_core::sender_logo::cache_dir();
        nightpost_core::sender_logo::find_logo(&email, &cache).map(|p| SenderLogo { png: p.png, fill: p.fill })
    }
}
