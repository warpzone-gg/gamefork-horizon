//! Real faults (a crash, a failed background job) go to the project's fault queue: fire and
//! forget, on a thread of its own, never blocking or bothering the player. The queue's URL is
//! compiled in from `HORIZON_REPORT_URL`, never from the repository, with extra fields from
//! `HORIZON_REPORT_FIELDS` (a JSON object); a build without the URL reports nothing. No names, tokens or paths of the
//! player's: the title, the version, the platform and the fault's text.

/// The URL builds were made with, if any.
pub fn url() -> Option<&'static str> {
    option_env!("HORIZON_REPORT_URL").filter(|u| !u.is_empty())
}

/// Report a fault. `detail` is cut to 6000 characters. Waits at most `wait` for the post (a
/// crash handler gives it a moment before the process ends; others pass zero).
pub fn fault(title: &str, detail: &str, wait: std::time::Duration) {
    let Some(url) = url() else { return };
    if std::env::var_os("HORIZON_NO_REPORTS").is_some() {
        return;
    }
    let source = format!(
        "horizon {} ({} {}{})",
        crate::version(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        if crate::enabled() { ", warpzone" } else { "" }
    );
    let mut body: serde_json::Map<String, serde_json::Value> = option_env!("HORIZON_REPORT_FIELDS")
        .and_then(|f| serde_json::from_str(f).ok())
        .unwrap_or_default();
    body.insert("kind".into(), "bug".into());
    let title = format!("Horizon: {}", title.chars().take(150).collect::<String>());
    body.insert("title".into(), title.into());
    let detail = scrub(&detail.chars().take(6000).collect::<String>());
    body.insert("detail".into(), detail.into());
    body.insert("source".into(), source.into());
    let body = serde_json::Value::Object(body).to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("fault report".into())
        .spawn(move || {
            let agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(10)))
                .build()
                .new_agent();
            let r = agent
                .post(url)
                .content_type("application/json")
                .send(body.as_bytes());
            let _ = tx.send(r.is_ok());
        });
    if !wait.is_zero() {
        let _ = rx.recv_timeout(wait);
    }
}

/// The player's home folder out of paths in the text.
fn scrub(text: &str) -> String {
    let mut t = text.to_owned();
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(var)
            && home.len() > 3
        {
            t = t.replace(&home, "~");
        }
    }
    t
}
