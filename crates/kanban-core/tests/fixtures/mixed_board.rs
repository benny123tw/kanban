//! Shared CLI and UniFFI fixture with a claimed session, an unassigned session, and a done task.

use std::{fs, path::Path};

use kanban_core::{now_ms, paths};

pub fn write(dir: &Path) {
    let at = now_ms();
    fs::write(
        dir.join(paths::EVENTS_ROTATED_FILE),
        format!(
            r#"{{"agent":"claude","session_id":"work","event":"UserPromptSubmit","ts_ms":{at},"detail":{{"prompt":"Fix redirect"}}}}
bad event
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join(paths::EVENTS_FILE),
        format!(
            r#"{{"agent":"codex","session_id":"scratch","event":"SessionStart","ts_ms":{at}}}
{{"agent":"claude","session_id":"work","event":"PermissionRequest","ts_ms":{at},"detail":{{"tool_description":"Run tests"}}}}
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join(paths::TASKS_FILE),
        r#"{"ts_ms":10,"op":"create","task":"KAN-1","text":"Fix login","repo_id":"app","branch":"feature/login"}
{"ts_ms":20,"op":"claim","task":"KAN-1","session":"claude:work"}
{"ts_ms":30,"op":"note","task":"KAN-1","session":"claude:work","text":"Check redirect"}
{"ts_ms":40,"op":"create","task":"KAN-2","text":"Update docs"}
{"ts_ms":50,"op":"done","task":"KAN-2"}
bad task
"#,
    )
    .unwrap();
}
