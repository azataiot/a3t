use crate::Home;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(2);

/// The access token of a web view that requires one. `az serve` reads it
/// when `--token` is not given, and the sync signal sends it as a bearer
/// header, so a machine that sets it can tell a host that requires it.
pub const TOKEN_ENV: &str = "A3T_SERVE_TOKEN";

// Tells the web host that the store remote has new commits. The host starts
// its own sync and answers before that sync ends, so this never waits for
// it. None when the host took the signal, and when no web view is set up.
pub fn tell_host(home: &Home) -> Option<String> {
    let reason = match home.web_url() {
        Ok(None) => return None,
        Ok(Some(url)) => match post(&url) {
            Ok(202) => return None,
            Ok(status) => format!("the host answered {status}"),
            Err(e) => e.to_string(),
        },
        Err(e) => e.to_string(),
    };
    Some(format!(
        "the web view is not told: {reason}. It shows the change after its next own sync"
    ))
}

fn post(url: &str) -> Result<u16, ureq::Error> {
    let mut request = ureq::Agent::config_builder()
        .timeout_global(Some(LIMIT))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent()
        .post(&format!("{url}/sync"));
    if let Some(token) = std::env::var(TOKEN_ENV).ok().filter(|t| !t.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let response = request.send_empty()?;
    Ok(response.status().as_u16())
}
