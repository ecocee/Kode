//! End-to-end tests for packages: a program importing a path dependency, the
//! lockfile, and the failure modes worth a good message.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn workspace(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-packages-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

fn kode(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kode"))
        .args(args)
        .current_dir(dir)
        .env("KODE_PACKAGE_CACHE", dir.join(".kode-cache"))
        .output()
        .expect("run kode")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn git_utils(dir: &Path) -> String {
    utils_package(dir);
    let repo = dir.join("libs/utils");
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Kode Test"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    git(&repo, &["rev-parse", "HEAD"])
}

fn git_url(repo: &Path) -> String {
    repo.to_string_lossy().replace('\\', "/")
}

fn make_tar(pkg: &Path, out: &Path) {
    let result = Command::new("tar")
        .args(["-czf"])
        .arg(out)
        .arg("-C")
        .arg(pkg)
        .arg(".")
        .output()
        .expect("run tar");
    assert!(
        result.status.success(),
        "tar failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

struct RegistryServer {
    url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Drop for RegistryServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve_registry(routes: Vec<(String, Vec<u8>)>) -> RegistryServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind registry");
    listener.set_nonblocking(true).expect("nonblocking");
    let addr = listener.local_addr().expect("addr");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let routes = Arc::new(routes);
    let handle = thread::spawn(move || {
        while !stop_thread.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // On Windows, a TcpStream accepted from a non-blocking
                    // TcpListener inherits non-blocking mode, causing read/write
                    // to fail with WouldBlock before the request arrives.
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                    // Read the whole request head before answering. Closing a
                    // socket with unread bytes makes Windows send a reset,
                    // which curl reports as "Connection was aborted".
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 8192 {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let req = String::from_utf8_lossy(&buf);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let (status, body) = match routes.iter().find(|(p, _)| p == path) {
                        Some((_, body)) => ("200 OK", body.clone()),
                        None => ("404 Not Found", b"not found".to_vec()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    // Wait for the client to close, so the socket is not
                    // dropped while the response is still in flight.
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut sink = [0u8; 64];
                    while matches!(stream.read(&mut sink), Ok(n) if n > 0) {}
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    RegistryServer {
        url: format!("http://{addr}"),
        stop,
        handle: Some(handle),
    }
}

fn registry_fixture(dir: &Path) -> (RegistryServer, String) {
    utils_package(dir);
    let archive = dir.join("utils-0.1.0.tar.gz");
    make_tar(&dir.join("libs/utils"), &archive);
    let bytes = std::fs::read(&archive).expect("archive");
    let checksum = kode_toolchain::sha256::hex(&bytes);
    let metadata = format!(
        "name = \"utils\"\nversion = \"0.1.0\"\narchive = \"utils-0.1.0.tar.gz\"\nsha256 = \"{checksum}\"\n"
    );
    let server = serve_registry(vec![
        ("/utils/0.1.0.toml".into(), metadata.into_bytes()),
        ("/utils/utils-0.1.0.tar.gz".into(), bytes),
    ]);
    (server, checksum)
}

fn find_named(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_named(&path, name) {
                return Some(found);
            }
        } else if path.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(path);
        }
    }
    None
}

fn utils_package(dir: &Path) {
    write(
        &dir.join("libs/utils/kode.toml"),
        "[package]\nname = \"utils\"\nversion = \"0.1.0\"\nroot = \"src\"\n",
    );
    write(
        &dir.join("libs/utils/src/strings.kode"),
        "pub fn shout(s: string) -> string => s.upper() + \"!\"\n",
    );
    std::fs::create_dir_all(dir.join("libs/utils/src")).expect("mkdir");
}

fn app_package(dir: &Path, deps: &str) {
    write(
        &dir.join("app/kode.toml"),
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nroot = \"src\"\n{deps}"),
    );
    write(
        &dir.join("app/src/main.kode"),
        "import \"utils/strings\" as u\nprint(u.shout(\"hi\"))\n",
    );
}

#[test]
fn runs_a_program_that_imports_a_dependency() {
    let dir = workspace("run");
    utils_package(&dir);
    app_package(
        &dir,
        "\n[dependencies]\nutils = { path = \"../libs/utils\" }\n",
    );

    let out = kode(&dir.join("app"), &["run", "src/main.kode"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "HI!");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runs_a_program_from_a_pinned_git_dependency_and_uses_the_cache_offline() {
    let dir = workspace("git-run");
    let rev = git_utils(&dir);
    let url = git_url(&dir.join("libs/utils"));
    app_package(
        &dir,
        &format!("\n[dependencies]\nutils = {{ git = \"{url}\", rev = \"{rev}\" }}\n"),
    );
    let app = dir.join("app");

    let out = kode(&app, &["run", "src/main.kode"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "HI!");

    let installed = kode(&app, &["install"]);
    assert!(
        installed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let lock = std::fs::read_to_string(app.join("kode.lock")).expect("lock");
    assert!(lock.contains(&format!("source = \"git+{url}\"")), "{lock}");
    assert!(lock.contains(&format!("rev = \"{rev}\"")));
    assert!(!lock.contains(".kode-cache"), "{lock}");
    assert_eq!(kode(&app, &["install"]).status.code(), Some(0));
    assert_eq!(
        lock,
        std::fs::read_to_string(app.join("kode.lock")).unwrap()
    );

    // The cached checkout is enough when the origin is gone.
    std::fs::remove_dir_all(dir.join("libs/utils")).unwrap();
    let cached = kode(&app, &["run", "src/main.kode"]);
    assert!(
        cached.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&cached.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&cached.stdout).trim(), "HI!");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn add_git_pins_the_commit_and_writes_the_lockfile() {
    let dir = workspace("git-add");
    assert!(kode(&dir, &["init", "shop"]).status.success());
    let rev = git_utils(&dir);
    let url = git_url(&dir.join("libs/utils"));

    let out = kode(&dir, &["add", "utils", "--git", &url, "--rev", &rev]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("kode.toml")).unwrap();
    assert!(manifest.contains(&format!("git = \"{url}\"")), "{manifest}");
    assert!(manifest.contains(&format!("rev = \"{rev}\"")), "{manifest}");
    let lock = std::fs::read_to_string(dir.join("kode.lock")).unwrap();
    assert!(lock.contains(&format!("rev = \"{rev}\"")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn git_dependency_failures_are_actionable() {
    let dir = workspace("git-errors");
    let rev = git_utils(&dir);
    let url = git_url(&dir.join("libs/utils"));
    let app = dir.join("app");

    app_package(
        &dir,
        &format!(
            "\n[dependencies]\nutils = {{ git = \"{url}\", rev = \"{}\" }}\n",
            "0".repeat(40)
        ),
    );
    let out = kode(&app, &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0418"), "{stderr}");
    assert!(stderr.contains("has no revision"), "{stderr}");

    app_package(
        &dir,
        &format!("\n[dependencies]\nutils = {{ git = \"{url}\", rev = \"{rev}\" }}\n"),
    );
    let out = kode(&app, &["install"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cached = find_named(&app.join(".kode-cache"), "strings.kode").expect("cached file");
    std::fs::write(&cached, "tampered\n").unwrap();
    let out = kode(&app, &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0418"), "{stderr}");
    assert!(stderr.contains("was modified"), "{stderr}");

    app_package(
        &dir,
        &format!(
            "\n[dependencies]\nutils = {{ git = \"{}\", rev = \"{rev}\" }}\n",
            git_url(&dir.join("missing"))
        ),
    );
    let out = kode(&app, &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0418"), "{stderr}");
    assert!(stderr.contains("cannot fetch"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runs_a_program_from_a_registry_dependency_and_uses_cache_offline() {
    let dir = workspace("registry-run");
    let (server, checksum) = registry_fixture(&dir);
    app_package(
        &dir,
        &format!(
            "\n[dependencies]\nutils = {{ registry = \"{}\", version = \"0.1.0\" }}\n",
            server.url
        ),
    );
    let app = dir.join("app");

    let out = kode(&app, &["run", "src/main.kode"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "HI!");

    let installed = kode(&app, &["install"]);
    assert!(
        installed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let lock = std::fs::read_to_string(app.join("kode.lock")).expect("lock");
    assert!(
        lock.contains(&format!("source = \"registry+{}\"", server.url)),
        "{lock}"
    );
    assert!(
        lock.contains(&format!("checksum = \"{checksum}\"")),
        "{lock}"
    );
    assert!(!lock.contains(".kode-cache"), "{lock}");

    drop(server);
    let cached = kode(&app, &["run", "src/main.kode"]);
    assert!(
        cached.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&cached.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&cached.stdout).trim(), "HI!");

    let cached_file = find_named(&app.join(".kode-cache"), "strings.kode").expect("cached file");
    std::fs::write(&cached_file, "tampered\n").unwrap();
    let out = kode(&app, &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0418"), "{stderr}");
    assert!(stderr.contains("was modified"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn add_registry_writes_the_manifest_and_lockfile() {
    let dir = workspace("registry-add");
    assert!(kode(&dir, &["init", "shop"]).status.success());
    let (server, checksum) = registry_fixture(&dir);

    let out = kode(
        &dir,
        &[
            "add",
            "utils",
            "--registry",
            &server.url,
            "--version",
            "0.1.0",
        ],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("kode.toml")).unwrap();
    assert!(
        manifest.contains(&format!("registry = \"{}\"", server.url)),
        "{manifest}"
    );
    assert!(manifest.contains("version = \"0.1.0\""), "{manifest}");
    let lock = std::fs::read_to_string(dir.join("kode.lock")).unwrap();
    assert!(
        lock.contains(&format!("checksum = \"{checksum}\"")),
        "{lock}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn registry_checksum_mismatch_is_e0418() {
    let dir = workspace("registry-checksum");
    utils_package(&dir);
    let archive = dir.join("utils-0.1.0.tar.gz");
    make_tar(&dir.join("libs/utils"), &archive);
    let bytes = std::fs::read(&archive).expect("archive");
    let metadata = format!(
        "name = \"utils\"\nversion = \"0.1.0\"\narchive = \"utils-0.1.0.tar.gz\"\nsha256 = \"{}\"\n",
        "0".repeat(64)
    );
    let server = serve_registry(vec![
        ("/utils/0.1.0.toml".into(), metadata.into_bytes()),
        ("/utils/utils-0.1.0.tar.gz".into(), bytes),
    ]);
    app_package(
        &dir,
        &format!(
            "\n[dependencies]\nutils = {{ registry = \"{}\", version = \"0.1.0\" }}\n",
            server.url
        ),
    );
    let out = kode(&dir.join("app"), &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0418"), "{stderr}");
    assert!(stderr.contains("checksum"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_writes_and_checks_the_lockfile() {
    let dir = workspace("install");
    utils_package(&dir);
    app_package(
        &dir,
        "\n[dependencies]\nutils = { path = \"../libs/utils\" }\n",
    );
    let app = dir.join("app");

    let first = kode(&app, &["install"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let lock = std::fs::read_to_string(app.join("kode.lock")).expect("lock");
    assert!(lock.contains("name = \"utils\""), "{lock}");
    assert!(lock.contains("version = \"0.1.0\""), "{lock}");
    assert!(lock.contains("path = \"../libs/utils\""), "{lock}");

    // Running install twice must produce identical bytes.
    let again = std::fs::read_to_string(app.join("kode.lock")).unwrap();
    assert!(kode(&app, &["install"]).status.success());
    assert_eq!(
        again,
        std::fs::read_to_string(app.join("kode.lock")).unwrap()
    );

    let check = kode(&app, &["install", "--check"]);
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );

    std::fs::write(app.join("kode.lock"), "# stale\n").unwrap();
    assert_eq!(kode(&app, &["install", "--check"]).status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_dependency_folder_is_e0412() {
    let dir = workspace("missing");
    app_package(
        &dir,
        "\n[dependencies]\nutils = { path = \"../nowhere\" }\n",
    );
    let out = kode(&dir.join("app"), &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0412"), "{stderr}");
    assert!(stderr.contains("utils"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_version_mismatch_is_e0413() {
    let dir = workspace("version");
    utils_package(&dir);
    app_package(
        &dir,
        "\n[dependencies]\nutils = { path = \"../libs/utils\", version = \"9.9\" }\n",
    );
    let out = kode(&dir.join("app"), &["check", "src/main.kode"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("E0413"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn init_creates_a_runnable_package_and_add_edits_it() {
    let dir = workspace("init");
    let out = kode(&dir, &["init", "notes"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("kode.toml").is_file());
    assert!(dir.join("src/main.kode").is_file());

    let run = kode(&dir, &["run", "src/main.kode"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("hello, notes"));

    utils_package(&dir);
    let add = kode(&dir, &["add", "utils", "--path", "libs/utils"]);
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("kode.toml")).unwrap();
    assert!(
        manifest.contains("utils = { path = \"libs/utils\" }"),
        "{manifest}"
    );
    assert!(dir.join("kode.lock").is_file());

    let remove = kode(&dir, &["remove", "utils"]);
    assert!(
        remove.status.success(),
        "{}",
        String::from_utf8_lossy(&remove.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("kode.toml")).unwrap();
    assert!(!manifest.contains("utils ="), "{manifest}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn doctor_checks_the_compiler_requirement() {
    let dir = workspace("doctor-version");
    let app = dir.join("app");
    std::fs::create_dir_all(&app).expect("mkdir");
    let manifest = app.join("kode.toml");

    // Newer than anything that exists: the doctor must say so and exit nonzero.
    write(
        &manifest,
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkode = \"99.0\"\n",
    );
    let out = kode(&app, &["doctor"]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "got:\n{text}");
    assert!(
        text.contains("needs kode 99.0 or newer") && text.contains("upgrade the compiler"),
        "got:\n{text}"
    );

    // An older requirement is met by this compiler.
    write(
        &manifest,
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkode = \"0.1\"\n",
    );
    let out = kode(&app, &["doctor"]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "got:\n{text}");
    assert!(!text.contains("needs kode"), "got:\n{text}");

    // A malformed requirement is a manifest error, not a silent pass.
    write(
        &manifest,
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkode = \"latest\"\n",
    );
    let out = kode(&app, &["doctor"]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "got:\n{text}");
    assert!(text.contains("compiler version"), "got:\n{text}");

    let _ = std::fs::remove_dir_all(&dir);
}
