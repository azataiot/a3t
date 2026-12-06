use crate::Home;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(2);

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
    let response = ureq::Agent::config_builder()
        .timeout_global(Some(LIMIT))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent()
        .post(&format!("{url}/sync"))
        .send_empty()?;
    Ok(response.status().as_u16())
}
