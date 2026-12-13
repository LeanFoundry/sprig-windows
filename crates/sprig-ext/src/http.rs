use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use crate::{Error, Result};

const MAX_BODY: u64 = 100 * 1024 * 1024;

/// HTTP GET following redirects, with a 30 s overall timeout and a 100 MB body cap.
pub fn fetch(url: &str) -> Result<Vec<u8>> {
    let tls = native_tls::TlsConnector::new().map_err(|e| Error::Http(format!("TLS setup failed: {e}")))?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout(Duration::from_secs(30))
        .redirects(10)
        .build();
    let resp = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, r) => Error::Http(format!("{} returned status {code}", r.get_url())),
        ureq::Error::Transport(t) => Error::Http(t.to_string()),
    })?;
    let mut body = Vec::new();
    resp.into_reader()
        .take(MAX_BODY + 1)
        .read_to_end(&mut body)
        .map_err(|e| Error::Http(format!("reading response from {url}: {e}")))?;
    if body.len() as u64 > MAX_BODY {
        return Err(Error::Http(format!("response from {url} exceeds 100 MB")));
    }
    Ok(body)
}
