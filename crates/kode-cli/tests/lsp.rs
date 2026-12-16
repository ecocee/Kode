//! An end-to-end test of `kode lsp`: it must answer `initialize`, report errors
//! for an unsaved buffer, and exit cleanly after `shutdown` / `exit`.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

fn frame(body: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
}

#[test]
fn reports_diagnostics_for_an_unsaved_buffer() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("main.kode");
    std::fs::write(&file, "print(1)\n").expect("write");
    // The URI goes inside hand-built JSON, so it must use forward slashes: a
    // Windows path keeps its backslashes, and `\U`, `\t` and friends inside a
    // JSON string are either invalid escapes or different characters. Editors
    // always send `/`-separated URIs, so this is what the server really sees.
    let uri = format!("file://{}", file.display().to_string().replace('\\', "/"));

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"x = 1\nprint(missing)\n"}}}}}}"#
        ),
        r#"{"jsonrpc":"2.0","id":2,"method":"shutdown","params":null}"#.to_string(),
        r#"{"jsonrpc":"2.0","method":"exit","params":null}"#.to_string(),
    ];

    let mut child = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start kode lsp");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for message in &messages {
            stdin.write_all(frame(message).as_bytes()).expect("write");
        }
        stdin.flush().expect("flush");
    }
    let mut stdout = String::new();
    child
        .stdout
        .as_mut()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read");
    let status = child.wait().expect("wait");
    let mut stderr = String::new();
    child
        .stderr
        .as_mut()
        .expect("stderr")
        .read_to_string(&mut stderr)
        .expect("read stderr");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !stderr.contains("malformed message"),
        "the server could not parse a request it was sent: {stderr}"
    );

    assert!(status.success(), "the server should exit 0 after shutdown");
    assert!(
        stdout.contains("\"capabilities\""),
        "no initialize result: {stdout}"
    );
    assert!(stdout.contains("\"hoverProvider\":true"), "{stdout}");
    assert!(
        stdout.contains("textDocument/publishDiagnostics"),
        "{stdout}"
    );
    assert!(
        stdout.contains("E0201"),
        "the unknown variable was not reported: {stdout}"
    );

    // Every message on stdout is framed, and the frames are valid JSON.
    let mut rest = stdout.as_str();
    let mut seen = 0;
    while let Some(pos) = rest.find("Content-Length: ") {
        rest = &rest[pos + "Content-Length: ".len()..];
        let (len_text, after) = rest.split_once("\r\n\r\n").expect("headers");
        let len: usize = len_text.trim().parse().expect("length");
        assert!(after.len() >= len, "a frame was cut short");
        let body = &after[..len];
        assert!(body.starts_with('{'), "frame is not JSON: {body}");
        seen += 1;
        rest = &after[len..];
    }
    // We expect at least the initialize reply, diagnostics, and the shutdown
    // acknowledgement. The server is allowed to send additional acknowledgements
    // or notifications between these frames, so the meaningful assertions are that
    // those three things arrive and the server exits 0.
    assert!(
        seen >= 3,
        "expected at least initialize + diagnostics + shutdown: {stdout}"
    );
    assert!(
        stdout.contains("textDocument/publishDiagnostics"),
        "no diagnostics: {stdout}"
    );
    assert!(
        stdout.contains("E0201"),
        "the unknown variable was not reported: {stdout}"
    );
    assert!(status.success(), "the server should exit 0 after shutdown");
    // The codec is a chunker, so the assertion must live inside the decode loop.
    assert!(
        rest.is_empty(),
        "trailing data after the last frame: {rest}"
    );
}

/// Frames on stdout, in order, with their bodies.
fn frames(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = stdout;
    while let Some(pos) = rest.find("Content-Length: ") {
        rest = &rest[pos + "Content-Length: ".len()..];
        let (len_text, after) = rest.split_once("\r\n\r\n").expect("headers");
        let len: usize = len_text.trim().parse().expect("length");
        out.push(after[..len].to_string());
        rest = &after[len..];
    }
    out
}

/// A `textDocument/didChange` carrying the whole new text (sync kind 1).
fn change(uri: &str, text: &str, version: usize) -> String {
    let quoted = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":{version}}},"contentChanges":[{{"text":"{quoted}"}}]}}}}"#
    )
}

/// Run the server over `messages`, pause for `settle`, then shut it down, and
/// return everything it wrote. The messages are written in one go, so a test
/// that sends two edits means two edits the server reads back to back.
fn run(messages: &[String], settle: std::time::Duration) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start kode lsp");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        let mut batch = String::new();
        for message in messages {
            batch.push_str(&frame(message));
        }
        stdin.write_all(batch.as_bytes()).expect("write");
        stdin.flush().expect("flush");
        std::thread::sleep(settle);
        stdin
            .write_all(
                frame(r#"{"jsonrpc":"2.0","id":9,"method":"shutdown","params":null}"#).as_bytes(),
            )
            .expect("write");
        stdin
            .write_all(frame(r#"{"jsonrpc":"2.0","method":"exit","params":null}"#).as_bytes())
            .expect("write");
        stdin.flush().expect("flush");
    }
    let mut stdout = String::new();
    child
        .stdout
        .as_mut()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read");
    child.wait().expect("wait");
    stdout
}

#[test]
fn a_change_is_checked_once_the_typing_pauses() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-change-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("main.kode");
    std::fs::write(&file, "print(1)\n").expect("write");
    let uri = format!("file://{}", file.display().to_string().replace('\\', "/"));

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"print(1)\n"}}}}}}"#
        ),
        // Two edits in a row, the second of which fixes the first.
        change(&uri, "x = 1\nprint(missing)\n", 2),
        change(&uri, "print(2)\n", 3),
    ];
    let stdout = run(&messages, std::time::Duration::from_millis(0));
    let _ = std::fs::remove_dir_all(&dir);
    let published: Vec<String> = frames(&stdout)
        .into_iter()
        .filter(|body| body.contains("textDocument/publishDiagnostics"))
        .collect();
    assert!(!published.is_empty(), "no diagnostics at all: {stdout}");
    assert!(
        published.iter().all(|body| !body.contains("E0201")),
        "a fixed buffer kept its error, or the two edits were checked separately:\n{published:#?}"
    );
    assert!(
        published
            .last()
            .is_some_and(|body| body.contains(r#""diagnostics":[]"#)),
        "the fixed buffer was not published as clean:\n{published:#?}"
    );
}

#[test]
fn a_change_without_a_following_request_is_published_after_the_pause() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-idle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("main.kode");
    std::fs::write(&file, "print(1)\n").expect("write");
    let uri = format!("file://{}", file.display().to_string().replace('\\', "/"));

    let mut child = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start kode lsp");
    let mut batch = String::new();
    for message in [
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"print(1)\n"}}}}}}"#
        ),
        // An edit that introduces an error; nothing at all follows it.
        change(&uri, "x = 1\nprint(missing)\n", 2),
    ] {
        batch.push_str(&frame(&message));
    }
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(batch.as_bytes())
        .expect("write");

    // stdin stays open while waiting, so the only way a diagnostic can arrive is
    // the server's own debounce timer firing. Reading happens on a thread
    // because the test must not block forever if the timer never fires.
    let mut stdout = child.stdout.take().expect("stdout");
    let (sender, receiver) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        let mut seen = Vec::new();
        loop {
            let n = match stdout.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            seen.extend_from_slice(&chunk[..n]);
            if sender
                .send(String::from_utf8_lossy(&seen).to_string())
                .is_err()
            {
                break;
            }
        }
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut reported = String::new();
    let mut found = false;
    while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
        match receiver.recv_timeout(remaining) {
            Ok(text) => {
                reported = text;
                if reported.contains("textDocument/publishDiagnostics")
                    && reported.contains("E0201")
                {
                    found = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }

    let _ = child.stdin.take();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        found,
        "an idle edit was never checked without a request to trigger it: {reported}"
    );
}

#[test]
fn rejects_unknown_methods_without_dying() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start kode lsp");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        stdin
            .write_all(
                frame(r#"{"jsonrpc":"2.0","id":7,"method":"textDocument/nope","params":{}}"#)
                    .as_bytes(),
            )
            .expect("write");
        stdin
            .write_all(
                frame(r#"{"jsonrpc":"2.0","id":8,"method":"shutdown","params":null}"#).as_bytes(),
            )
            .expect("write");
        stdin
            .write_all(frame(r#"{"jsonrpc":"2.0","method":"exit","params":null}"#).as_bytes())
            .expect("write");
        stdin.flush().expect("flush");
    }

    let mut stdout = String::new();
    child
        .stdout
        .as_mut()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read");
    child.wait().expect("wait");
    assert!(
        stdout.contains("-32601"),
        "no method-not-found error: {stdout}"
    );
    assert!(stdout.contains("\"id\":7"), "{stdout}");
}

#[test]
fn code_actions_offer_quick_fixes_for_unused_and_unknown_names() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-actions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let unused = dir.join("unused.kode");
    let typo = dir.join("typo.kode");
    std::fs::write(&unused, "name = \"x\"\nprint(\"ok\")\n").expect("write");
    std::fs::write(&typo, "name = \"x\"\nprint(nmae)\n").expect("write");
    let unused_uri = format!("file://{}", unused.display().to_string().replace('\\', "/"));
    let typo_uri = format!("file://{}", typo.display().to_string().replace('\\', "/"));

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{unused_uri}","languageId":"kode","version":1,"text":"name = \"x\"\nprint(\"ok\")\n"}}}}}}"#
        ),
        format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{unused_uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":2,"character":0}}}},"context":{{"diagnostics":[]}}}}}}"#
        ),
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{typo_uri}","languageId":"kode","version":1,"text":"name = \"x\"\nprint(nmae)\n"}}}}}}"#
        ),
        format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{typo_uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":2,"character":0}}}},"context":{{"diagnostics":[]}}}}}}"#
        ),
        r#"{"jsonrpc":"2.0","id":2,"method":"shutdown","params":null}"#.to_string(),
        r#"{"jsonrpc":"2.0","method":"exit","params":null}"#.to_string(),
    ];

    let mut child = Command::new(env!("CARGO_BIN_EXE_kode"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start kode lsp");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for message in &messages {
            stdin.write_all(frame(message).as_bytes()).expect("write");
        }
        stdin.flush().expect("flush");
    }
    let mut stdout = String::new();
    child
        .stdout
        .as_mut()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read");
    let status = child.wait().expect("wait");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(status.success(), "the server should exit 0 after shutdown");
    assert!(stdout.contains("\"codeActionProvider\""), "{stdout}");
    assert!(stdout.contains("\"kind\":\"quickfix\""), "{stdout}");
    assert!(
        stdout.contains("Prefix `name` with `_`"),
        "no unused-variable quick fix: {stdout}"
    );
    assert!(
        stdout.contains("Replace `nmae` with `name`"),
        "no did-you-mean quick fix: {stdout}"
    );
    assert!(
        stdout.contains(&format!(
            "\"changes\":{{\"{unused_uri}\":[{{\"range\":{{\"start\":{{\"line\":0,\"character\":0}},\"end\":{{\"line\":0,\"character\":4}}}},\"newText\":\"_name\"}}]}}"
        )),
        "unused-variable edit has the wrong URI, range or text: {stdout}"
    );
    assert!(
        stdout.contains(&format!(
            "\"changes\":{{\"{typo_uri}\":[{{\"range\":{{\"start\":{{\"line\":1,\"character\":6}},\"end\":{{\"line\":1,\"character\":10}}}},\"newText\":\"name\"}}]}}"
        )),
        "did-you-mean edit has the wrong URI, range or text: {stdout}"
    );
}

#[test]
fn code_actions_respect_range_filtering_and_malformed_params() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-action-ranges-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("main.kode");
    let missing = dir.join("missing.kode");
    std::fs::write(&file, "name = \"x\"\nprint(\"ok\")\n").expect("write");
    std::fs::write(&missing, "import \"./nope\"\n").expect("write");
    let uri = format!("file://{}", file.display().to_string().replace('\\', "/"));
    let missing_uri = format!(
        "file://{}",
        missing.display().to_string().replace('\\', "/")
    );
    let open = |uri: &str, text: &str| {
        let quoted = text
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"{quoted}"}}}}}}"#
        )
    };
    let action = |id: usize, params: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/codeAction","params":{params}}}"#
        )
    };
    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        open(&uri, "name = \"x\"\nprint(\"ok\")\n"),
        // Outside the diagnostic's range: no action.
        action(3, &format!(r#"{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":1,"character":0}},"end":{{"line":1,"character":1}}}},"context":{{"diagnostics":[]}}}}"#)),
        // Overlapping the diagnostic: the quick fix is returned.
        action(4, &format!(r#"{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":1}},"end":{{"line":0,"character":2}}}},"context":{{"diagnostics":[]}}}}"#)),
        // Missing textDocument and malformed range values must not crash the server.
        action(5, "{}"),
        action(6, &format!(r#"{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":"bad","character":0}},"end":{{"line":0,"character":0}}}},"context":{{"diagnostics":[]}}}}"#)),
        // An unsupported diagnostic (missing import) returns no guessed edit.
        open(&missing_uri, "import \"./nope\"\n"),
        action(7, &format!(r#"{{"textDocument":{{"uri":"{missing_uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":1,"character":0}}}},"context":{{"diagnostics":[]}}}}"#)),
    ];
    let stdout = run(&messages, std::time::Duration::from_millis(0));
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        stdout.contains("\"id\":3,\"result\":[]"),
        "a range outside the diagnostic returned an action: {stdout}"
    );
    assert!(
        stdout.contains("\"id\":4,\"result\":[{\"title\":\"Prefix `name` with `_`\""),
        "an overlapping range did not return the quick fix: {stdout}"
    );
    assert!(
        stdout.contains("\"id\":5,\"result\":[]"),
        "a codeAction without textDocument did not return an empty list: {stdout}"
    );
    assert!(
        stdout.contains("\"id\":6,"),
        "a malformed range stopped the server from answering: {stdout}"
    );
    assert!(
        stdout.contains("\"id\":7,\"result\":[]"),
        "a missing-import diagnostic produced a guessed edit: {stdout}"
    );
}

#[test]
fn code_actions_offer_missing_import_quick_fix() {
    // Same stem in a subdirectory: the import is rewritten to the existing module.
    let dir = std::env::temp_dir().join(format!("kode-lsp-missing-subdir-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).expect("temp dir");
    std::fs::write(dir.join("lib").join("util.kode"), "fn helper() {}\n").expect("write");
    let main = dir.join("main.kode");
    std::fs::write(&main, "import \"./util\"\nfn main() { print(\"ok\") }\n").expect("write");
    let uri = format!("file://{}", main.display().to_string().replace('\\', "/"));

    let open = |text: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"{text}"}}}}}}"#,
            uri = uri,
            text = text
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
        )
    };
    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        open("import \"./util\"\nfn main() { print(\"ok\") }\n"),
        format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":1,"character":0}}}},"context":{{"diagnostics":[]}}}}}}"#,
            uri = uri
        ),
    ];
    let stdout = run(&messages, std::time::Duration::from_millis(0));
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        stdout.contains("Replace `\\\"./util\\\"` with `\\\"./lib/util\\\"`"),
        "no subdirectory quick fix: {stdout}"
    );
    assert!(
        stdout.contains("./lib/util"),
        "wrong subdirectory edit: {stdout}"
    );

    // Typo case: a close module name is suggested.
    let dir = std::env::temp_dir().join(format!("kode-lsp-missing-typo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(dir.join("util.kode"), "fn helper() {}\n").expect("write");
    let main = dir.join("main.kode");
    std::fs::write(&main, "import \"./utl\"\nfn main() { print(\"ok\") }\n").expect("write");
    let uri = format!("file://{}", main.display().to_string().replace('\\', "/"));

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"import \"./utl\"\nfn main() {{ print(\"ok\") }}\n"}}}}}}"#,
            uri = uri
        ),
        format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":1,"character":0}}}},"context":{{"diagnostics":[]}}}}}}"#,
            uri = uri
        ),
    ];
    let stdout = run(&messages, std::time::Duration::from_millis(0));
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        stdout.contains("Replace `\\\"./utl\\\"` with `\\\"./util\\\"`"),
        "no typo quick fix: {stdout}"
    );
    assert!(stdout.contains("./util"), "wrong typo edit: {stdout}");

    // No candidate: nothing is suggested.
    let dir = std::env::temp_dir().join(format!("kode-lsp-missing-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let main = dir.join("main.kode");
    std::fs::write(&main, "import \"./nope\"\nfn main() { print(\"ok\") }\n").expect("write");
    let uri = format!("file://{}", main.display().to_string().replace('\\', "/"));

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#.to_string(),
        format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"kode","version":1,"text":"import \"./nope\"\nfn main() {{ print(\"ok\") }}\n"}}}}}}"#,
            uri = uri
        ),
        format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/codeAction","params":{{"textDocument":{{"uri":"{uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":1,"character":0}}}},"context":{{"diagnostics":[]}}}}}}"#,
            uri = uri
        ),
    ];
    let stdout = run(&messages, std::time::Duration::from_millis(0));
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        stdout.contains(r#""id":2,"result":[]"#),
        "a missing import without a candidate returned an action: {stdout}"
    );
}
