//! `extern fn` against a real C library built in the test's temp folder.

use std::path::PathBuf;
use std::process::Command;

fn kode() -> String {
    std::env::var("KODE_TEST_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_kode").to_string())
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kode-ffi-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cc() -> Option<String> {
    for name in ["cc", "clang", "gcc"] {
        if Command::new(name).arg("--version").output().is_ok() {
            return Some(name.to_string());
        }
    }
    None
}

fn ar() -> Option<String> {
    for name in ["ar", "llvm-ar"] {
        if Command::new(name).arg("--version").output().is_ok() {
            return Some(name.to_string());
        }
    }
    None
}

#[test]
fn calls_a_c_fixture_library() {
    let (Some(cc), Some(ar)) = (cc(), ar()) else {
        eprintln!("skipping: no C compiler or ar on PATH");
        return;
    };
    let dir = temp_dir("fixture");
    let c = dir.join("fixture.c");
    std::fs::write(
        &c,
        "long long fixture_add(long long a, long long b) { return a + b; }\n\
         double fixture_scale(double x, double y) { return x * y; }\n\
         int fixture_not(int b) { return !b; }\n",
    )
    .unwrap();
    let obj = dir.join("fixture.o");
    let lib = dir.join("libfixture.a");
    let status = Command::new(&cc)
        .args(["-c"])
        .arg(&c)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "cc failed to build the fixture");
    let status = Command::new(&ar)
        .arg("rcs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "ar failed to archive the fixture");

    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern fn fixture_add(a: int, b: int) -> int\n\n\
         extern fn fixture_scale(x: float, y: float) -> float\n\n\
         extern fn fixture_not(b: bool) -> bool\n\n\
         print(fixture_add(2, 3))\n\
         print(fixture_scale(1.5, 2.0))\n\
         print(fixture_not(false))\n",
    )
    .unwrap();
    let out = Command::new(kode())
        .arg("run")
        .arg(&src)
        .arg("--link-search")
        .arg(&dir)
        .arg("--link-lib")
        .arg("fixture")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "kode run failed:\n{stderr}");
    assert_eq!(stdout, "5\n3.0\ntrue\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn calls_a_c_fixture_with_strings_pointers_and_callbacks() {
    let (Some(cc), Some(ar)) = (cc(), ar()) else {
        eprintln!("skipping: no C compiler or ar on PATH");
        return;
    };
    let dir = temp_dir("extended");
    let c = dir.join("fixture.c");
    std::fs::write(
        &c,
        "#include <string.h>\n\
         long long fixture_strlen(const char *s) { return (long long)strlen(s); }\n\
         void *fixture_ptr(void) { static char data[] = \"ptr\"; return data; }\n\
         long long fixture_ptr_byte(void *p) { return p ? (long long)(unsigned char)*(const char *)p : -1; }\n\
         long long fixture_apply(long long (*cb)(long long), long long x) { return cb(x); }\n\
         void fixture_each(void (*cb)(long long), long long x) { cb(x); }\n",
    )
    .unwrap();
    let obj = dir.join("fixture.o");
    let lib = dir.join("libfixture.a");
    let status = Command::new(&cc)
        .args(["-c"])
        .arg(&c)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "cc failed to build the fixture");
    let status = Command::new(&ar)
        .arg("rcs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "ar failed to archive the fixture");

    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern fn fixture_strlen(s: string) -> int\n\n\
         extern fn fixture_ptr() -> ptr\n\n\
         extern fn fixture_ptr_byte(p: ptr) -> int\n\n\
         extern fn fixture_apply(cb: fn(int) -> int, x: int) -> int\n\n\
         extern fn fixture_each(cb: fn(int) -> nothing, x: int)\n\n\
         fn twice(x: int) -> int => x * 2\n\n\
         fn show(x: int) {\n\
             print(x)\n\
         }\n\n\
         name: string = \"snake\" + \" game\"\n\
         print(fixture_strlen(\"hello\"))\n\
         print(fixture_strlen(\"\"))\n\
         print(fixture_strlen(name))\n\
         print(fixture_strlen(\"${name}!\"))\n\
         p: ptr = fixture_ptr()\n\
         q: ptr = none\n\
         print(p != none, q == none, p == fixture_ptr())\n\
         print(fixture_ptr_byte(p))\n\
         print(fixture_apply(twice, 21))\n\
         fixture_each(show, 7)\n",
    )
    .unwrap();
    let out = Command::new(kode())
        .arg("run")
        .arg(&src)
        .arg("--link-search")
        .arg(&dir)
        .arg("--link-lib")
        .arg("fixture")
        .env("KODE_LEAK_CHECK", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "kode run failed:\n{stderr}");
    assert_eq!(stdout, "5\n0\n10\n11\ntrue true true\n112\n42\n7\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_closure_cannot_be_passed_as_a_c_callback() {
    let dir = temp_dir("closure");
    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern fn fixture_apply(cb: fn(int) -> int, x: int) -> int\n\n\
         f: fn(int) -> int = |x: int| x + 1\n\
         print(fixture_apply(f, 1))\n",
    )
    .unwrap();
    let out = Command::new(kode())
        .arg("check")
        .arg(&src)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the closure must be rejected");
    assert!(
        stderr.contains("E0208") && stderr.contains("named function"),
        "expected E0208 named-function error:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unlinked_extern_symbol_is_a_link_error() {
    let dir = temp_dir("missing");
    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern fn definitely_not_a_real_symbol(x: int) -> int\n\nprint(definitely_not_a_real_symbol(1))\n",
    )
    .unwrap();
    let out = Command::new(kode()).arg("run").arg(&src).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the link must fail");
    assert!(
        stderr.contains("definitely_not_a_real_symbol"),
        "the missing symbol should be named:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn calls_a_c_fixture_with_structs_by_value() {
    let (Some(cc), Some(ar)) = (cc(), ar()) else {
        eprintln!("skipping: no C compiler or ar on PATH");
        return;
    };
    let dir = temp_dir("structs");
    let c = dir.join("fixture.c");
    std::fs::write(
        &c,
        "typedef struct { unsigned char r, g, b, a; } Color;\n\
         typedef struct { double x, y; } Vec2;\n\
         Color make_color(unsigned char r, unsigned char g, unsigned char b, unsigned char a) {\n\
             Color c = { r, g, b, a }; return c;\n\
         }\n\
         int color_sum(Color c) { return c.r + c.g + c.b + c.a; }\n\
         Vec2 make_vec(double x, double y) { Vec2 v = { x, y }; return v; }\n\
         double vec_sum(Vec2 v) { return v.x + v.y; }\n\
         Vec2 scale_vec(Vec2 v, double s) { v.x *= s; v.y *= s; return v; }\n",
    )
    .unwrap();
    let obj = dir.join("fixture.o");
    let lib = dir.join("libfixture.a");
    let status = Command::new(&cc)
        .args(["-c"])
        .arg(&c)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "cc failed to build the fixture");
    let status = Command::new(&ar)
        .arg("rcs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success(), "ar failed to archive the fixture");

    let src = dir.join("main.kode");
    std::fs::write(
        &src,
        "extern struct Color {\n\
             r: u8\n\
             g: u8\n\
             b: u8\n\
             a: u8\n\
         }\n\n\
         extern struct Vec2 {\n\
             x: f64\n\
             y: f64\n\
         }\n\n\
         extern fn make_color(r: int, g: int, b: int, a: int) -> Color\n\n\
         extern fn color_sum(c: Color) -> int\n\n\
         extern fn make_vec(x: float, y: float) -> Vec2\n\n\
         extern fn vec_sum(v: Vec2) -> float\n\n\
         extern fn scale_vec(v: Vec2, s: float) -> Vec2\n\n\
         c: Color = make_color(1, 2, 3, 4)\n\
         print(color_sum(c))\n\
         print(c.r, c.g, c.b, c.a)\n\n\
         v: Vec2 = make_vec(1.5, 2.5)\n\
         print(vec_sum(v))\n\
         w: Vec2 = scale_vec(v, 2.0)\n\
         print(w.x, w.y)\n",
    )
    .unwrap();
    let out = Command::new(kode())
        .arg("run")
        .arg(&src)
        .arg("--link-search")
        .arg(&dir)
        .arg("--link-lib")
        .arg("fixture")
        .env("KODE_LEAK_CHECK", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "kode run failed:\n{stderr}");
    assert_eq!(stdout, "10\n1 2 3 4\n4.0\n3.0 5.0\n");
    let _ = std::fs::remove_dir_all(&dir);
}
