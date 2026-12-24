//! Shape checks on the generated IR (no clang needed).

use kode_llvm::{emit, program_from_source};

fn ir(src: &str) -> String {
    let mir = program_from_source(src, "<test>").expect("front end accepts the program");
    emit(&mir).expect("IR generation")
}

#[test]
fn functions_arguments_and_calls() {
    let text = ir("\
fn add(a: int, b: int) -> int {
    return a + b
}
print(add(2, 3))
");
    assert!(
        text.contains("define i64 @\"kode_fn_add\"(i64 %p0, i64 %p1)"),
        "{text}"
    );
    assert!(
        text.contains("call i64 @\"kode_fn_add\"(i64 2, i64 3)"),
        "{text}"
    );
    assert!(text.contains("call void @\"kode_print_int\""), "{text}");
    assert!(text.contains("define i32 @main()"), "{text}");
    assert!(text.contains("call void @kode_rt_init()"), "{text}");
}

#[test]
fn comparisons_branches_and_loops() {
    let text = ir("\
total = 0
for i in 0..10 {
    total += i
}
print(total)
");
    assert!(text.contains("icmp slt i64"), "loop condition:\n{text}");
    assert!(text.contains("br i1"), "conditional branch:\n{text}");
    assert!(text.contains("label %bb"), "{text}");
}

#[test]
fn division_calls_the_checked_helper() {
    let text = ir("d = 2\nprint(7 / d)\n");
    assert!(text.contains("call void @kode_div_zero()"), "{text}");
    assert!(text.contains("sdiv i64"), "{text}");
    assert!(text.contains("icmp eq i64"), "{text}");
    let const_text = ir("print(7 / 2)\n");
    assert!(const_text.contains("sdiv i64"), "{const_text}");
    assert!(
        !const_text.contains("call void @kode_div_zero()"),
        "{const_text}"
    );
}

#[test]
fn shifts_guard_the_count() {
    let text = ir("print(1 << 64)\n");
    assert!(
        text.contains("add i64 0, 0") || text.contains("shl i64"),
        "{text}"
    );
    let text = ir("n = 64\nprint(1 << n)\n");
    assert!(text.contains("icmp uge i64"), "{text}");
    assert!(text.contains("select i1"), "{text}");
}

#[test]
fn floats_are_double() {
    let text = ir("x = 1.5 * 2.0\nprint(x)\n");
    assert!(text.contains("fmul double"), "{text}");
    assert!(
        text.contains("call void @\"kode_print_float\"(double"),
        "{text}"
    );
}

#[test]
fn strings_use_the_static_layout() {
    let text = ir("print(\"hi\")\n");
    assert!(
        text.contains("@kode_str_0 = private unnamed_addr constant"),
        "{text}"
    );
    assert!(text.contains("ptrtoint ptr @kode_str_0 to i64"), "{text}");
}

#[test]
fn debug_ir_has_locations_and_line_tables() {
    let src =
        "fn boom(a: int, b: int) -> int {\n    y = a / b\n    return y\n}\n\nprint(boom(3, 0))\n";
    let mir = program_from_source(src, "<test>").expect("front end accepts the program");
    let text = kode_llvm::emit_with_debug(
        &mir,
        kode_target::TargetSpec::host(),
        true,
        "x.kode",
        "/tmp",
    )
    .expect("IR generation");
    assert!(text.contains("declare void @kode_debug_enable()"), "{text}");
    assert!(text.contains("call void @kode_debug_enable()"), "{text}");
    assert!(
        text.contains("!DILocation(line: 2"),
        "line 2 missing:\n{text}"
    );
    assert!(
        text.contains("!DILocation(line: 3"),
        "line 3 missing:\n{text}"
    );
    assert!(
        text.lines()
            .any(|l| l.contains("kode_div_zero") && l.contains("!dbg")
                || l.contains("sdiv i64") && l.contains("!dbg")),
        "calls must carry !dbg:\n{text}"
    );
    assert!(
        text.contains("DIFile(filename: \"x.kode\", directory: \"/tmp\")"),
        "{text}"
    );
    let plain = emit(&mir).expect("IR generation");
    assert!(
        !plain.contains("!dbg"),
        "default IR must not carry debug info"
    );
    assert!(
        !plain.contains("kode_debug_enable"),
        "default IR must not call debug init"
    );
}

#[test]
fn debug_object_has_a_line_table() {
    let src =
        "fn boom(a: int, b: int) -> int {\n    y = a / b\n    return y\n}\n\nprint(boom(3, 0))\n";
    let mir = program_from_source(src, "<test>").expect("front end accepts the program");
    let text = kode_llvm::emit_with_debug(
        &mir,
        kode_target::TargetSpec::host(),
        true,
        "x.kode",
        "/tmp",
    )
    .expect("IR generation");
    let dir = std::env::temp_dir().join(format!("kode-dbg-obj-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("x.o");
    let result = kode_llvm::compile_ir_for(&text, &obj, "-O2", kode_target::TargetSpec::host());
    if let Err(e) = result {
        eprintln!("skipping debug object test: {e}");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let bytes = std::fs::read(&obj).unwrap();
    let has = bytes.windows(10).any(|w| w == b"debug_line");
    assert!(has, "object has no debug_line section; IR:\n{text}");

    let plain = emit(&mir).expect("IR generation");
    let plain_obj = dir.join("plain.o");
    kode_llvm::compile_ir_for(&plain, &plain_obj, "-O2", kode_target::TargetSpec::host())
        .expect("plain object");
    let plain_bytes = std::fs::read(&plain_obj).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !plain_bytes.windows(10).any(|w| w == b"debug_line"),
        "a default object must not carry debug sections"
    );
}
