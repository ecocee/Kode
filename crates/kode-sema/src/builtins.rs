/// Functions that are part of the language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    Print,
    /// Like `print`, on the diagnostic stream.
    Stderr,
    Len,
    Bytes,
    StringBuilder,
    Int,
    Float,
    Str,
    Assert,
    DebugAssert,
    Channel,
    Send,
    Recv,
    Close,
}

pub const BUILTIN_NAMES: &[&str] = &[
    "print",
    "stderr",
    "len",
    "bytes",
    "StringBuilder",
    "int",
    "float",
    "string",
    "assert",
    "debug_assert",
    "channel",
    "send",
    "recv",
    "close",
];

pub fn lookup(name: &str) -> Option<Builtin> {
    Some(match name {
        "print" => Builtin::Print,
        "stderr" => Builtin::Stderr,
        "len" => Builtin::Len,
        "bytes" => Builtin::Bytes,
        "StringBuilder" => Builtin::StringBuilder,
        "int" => Builtin::Int,
        "float" => Builtin::Float,
        "string" => Builtin::Str,
        "assert" => Builtin::Assert,
        "debug_assert" => Builtin::DebugAssert,
        "channel" => Builtin::Channel,
        "send" => Builtin::Send,
        "recv" => Builtin::Recv,
        "close" => Builtin::Close,
        _ => return None,
    })
}
