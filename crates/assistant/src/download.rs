//! How the session's downloads reach the network.

use reframe_agent::model::{File, fetch_file};
use reframe_media::CancelToken;
use reframe_session::downloads::{Answer, Transport};

/// HTTPS with the certificates this system trusts.
pub struct Web;

impl Transport for Web {
    // A silent server is given up after a while, so stopping takes that long at most.
    fn get(&self, url: &str, from: u64, _: &CancelToken) -> Result<Answer, String> {
        match fetch_file(url, from)? {
            File::Body { from, reader } => Ok(Answer::Body { from, reader }),
            File::Moved(to) => Ok(Answer::Moved(to)),
        }
    }
}
