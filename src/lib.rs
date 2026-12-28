pub mod cli;
pub mod server;

// chromiumoxide and scraper are only used by the `live-tests` test targets. They
// live in [dependencies] (not [dev-dependencies]) so they can be optional, and
// this marks them as used so cargo's `unused_dependencies` lint stays quiet.
#[cfg(feature = "live-tests")]
use {chromiumoxide as _, scraper as _};
