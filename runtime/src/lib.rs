pub mod collections;
pub mod stdlib;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::io::{self, BufRead, Write};
use std::os::raw::c_char;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RlKind {
    Nothing = 0,
    Int = 1,
    Float = 2,
    Bool = 3,
    Char = 4,
    Text = 5,
    List = 6,
    Map = 7,
    Set = 8,
    Object = 9,
    Closure = 10,
    Error = 11,
}

#[repr(C)]
pub struct RlVal {
    pub ref_count: AtomicUsize,
    pub weak_count: AtomicUsize,
    pub kind: RlKind,
    pub type_id: u32,
    pub payload: RlPayload,
}

pub enum RlPayload {
    Nothing,
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    Text(String),
    List(Mutex<Vec<*mut RlVal>>),
    Map(Mutex<Vec<(String, *mut RlVal, *mut RlVal)>>), // preserves insertion order + key obj
    Set(Mutex<Vec<(String, *mut RlVal)>>),
    Object {
        class_id: i64,
        fields: Mutex<Vec<*mut RlVal>>,
    },
    Closure {
        fn_ptr: usize,
        arity: i64,
        env: *mut RlVal,
    },
    Error {
        code: i64,
        message: String,
        origin: std::sync::OnceLock<(i64, i64, i64)>,
    },
}

// Safety: RlVal payloads use Mutex / AtomicUsize for interior mutability
unsafe impl Send for RlVal {}
unsafe impl Sync for RlVal {}

pub fn alloc_val(kind: RlKind, type_id: u32, payload: RlPayload) -> *mut RlVal {
    let boxed = Box::new(RlVal {
        ref_count: AtomicUsize::new(1),
        weak_count: AtomicUsize::new(0),
        kind,
        type_id,
        payload,
    });
    Box::into_raw(boxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_retain(ptr: *mut RlVal) -> *mut RlVal {
    if !ptr.is_null() {
        unsafe {
            (*ptr).ref_count.fetch_add(1, Ordering::Relaxed);
        }
    }
    ptr
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_release(ptr: *mut RlVal) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        if (*ptr).ref_count.fetch_sub(1, Ordering::AcqRel) == 1 {
            match &(*ptr).payload {
                RlPayload::List(m) => {
                    if let Ok(items) = m.lock() {
                        for &item in items.iter() {
                            rl_release(item);
                        }
                    }
                }
                RlPayload::Map(m) => {
                    if let Ok(entries) = m.lock() {
                        for &(_, k, v) in entries.iter() {
                            rl_release(k);
                            rl_release(v);
                        }
                    }
                }
                RlPayload::Set(m) => {
                    if let Ok(entries) = m.lock() {
                        for &(_, v) in entries.iter() {
                            rl_release(v);
                        }
                    }
                }
                RlPayload::Object { fields, .. } => {
                    if let Ok(fs) = fields.lock() {
                        for &f in fs.iter() {
                            rl_release(f);
                        }
                    }
                }
                RlPayload::Closure { env, .. } => {
                    rl_release(*env);
                }
                _ => {}
            }
            drop(Box::from_raw(ptr));
        }
    }
}

thread_local! {
    static ACTIVE_ERROR: RefCell<Option<*mut RlVal>> = const { RefCell::new(None) };
    static CLI_ARGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static DBG_SESSION: RefCell<Option<DebugClient>> = const { RefCell::new(None) };
}

static EXIT_CODE: AtomicI32 = AtomicI32::new(0);

struct DebugClient {
    stream: std::net::TcpStream,
}

pub fn set_error(code: i64, msg: impl Into<String>) {
    let err = alloc_val(
        RlKind::Error,
        0,
        RlPayload::Error {
            origin: Default::default(),
            code,
            message: msg.into(),
        },
    );
    ACTIVE_ERROR.with(|cell| {
        if let Some(old) = cell.borrow_mut().replace(err) {
            rl_release(old);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_has_error_at(file: i64, line: i64, column: i64) -> i8 {
    ACTIVE_ERROR.with(|cell| {
        let Some(ptr) = *cell.borrow() else { return 0 };
        // The error slot owns this value until take_error. Keep the first
        // failing statement as the error travels through callers and cleanup.
        if let RlPayload::Error { origin, .. } = unsafe { &(*ptr).payload } {
            if line > 0 {
                let _ = origin.set((file, line, column));
            }
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_has_error() -> i8 {
    ACTIVE_ERROR.with(|cell| i8::from(cell.borrow().is_some()))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_take_error() -> *mut RlVal {
    ACTIVE_ERROR.with(|cell| {
        cell.borrow_mut().take().unwrap_or_else(|| {
            alloc_val(
                RlKind::Error,
                0,
                RlPayload::Error {
                    origin: Default::default(),
                    code: 0,
                    message: String::new(),
                },
            )
        })
    })
}

// Takes ownership of a value previously returned by rl_take_error.
#[unsafe(no_mangle)]
pub extern "C" fn rl_restore_error(error: *mut RlVal) {
    ACTIVE_ERROR.with(|cell| {
        if let Some(old) = cell.replace(Some(error)) {
            rl_release(old);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_error_message(err: *mut RlVal) -> *mut RlVal {
    if err.is_null() {
        return make_text("");
    }
    unsafe {
        if let RlPayload::Error { message, .. } = &(*err).payload {
            make_text(message)
        } else {
            make_text("")
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_throw(msg_ptr: *mut RlVal) {
    let msg = val_to_rust_string(msg_ptr);
    set_error(1, msg);
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_report_uncaught_error() -> i32 {
    let has = ACTIVE_ERROR.with(|cell| {
        if let Some(err) = cell.borrow_mut().take() {
            let msg = unsafe {
                if let RlPayload::Error {
                    message, origin, ..
                } = &(*err).payload
                {
                    match origin.get() {
                        Some((file, line, col)) => {
                            format!("{message} (source {file}, line {line}, column {col})")
                        }
                        None => message.clone(),
                    }
                } else {
                    "Unknown runtime error".to_string()
                }
            };
            eprintln!("RLang Runtime Error: {}", msg);
            rl_release(err);
            true
        } else {
            false
        }
    });
    if has {
        1
    } else {
        EXIT_CODE.load(Ordering::Relaxed)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_rt_init(argc: i32, argv: *const *const c_char) {
    let mut args = Vec::new();
    if argc > 0 && !argv.is_null() {
        for i in 0..argc as isize {
            unsafe {
                let p = *argv.offset(i);
                if !p.is_null() {
                    if let Ok(s) = CStr::from_ptr(p).to_str() {
                        args.push(s.to_string());
                    }
                }
            }
        }
    }
    CLI_ARGS.with(|cell| *cell.borrow_mut() = args);

    if let Ok(addr) = std::env::var("RLANG_DEBUG_ADDR") {
        if let Ok(stream) = std::net::TcpStream::connect(&addr) {
            DBG_SESSION.with(|cell| {
                *cell.borrow_mut() = Some(DebugClient { stream });
            });
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_rt_shutdown() {
    DBG_SESSION.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_dbg_hook(file_id: i64, line: i64, col: i64) {
    DBG_SESSION.with(|cell| {
        if let Some(ref mut client) = *cell.borrow_mut() {
            let msg = format!("STEP {}:{}:{}\n", file_id, line, col);
            let _ = client.stream.write_all(msg.as_bytes());
            let _ = client.stream.flush();
            let mut reader = std::io::BufReader::new(&client.stream);
            let mut resp = String::new();
            let _ = reader.read_line(&mut resp);
        }
    });
}

pub fn make_text(s: &str) -> *mut RlVal {
    alloc_val(RlKind::Text, 0, RlPayload::Text(s.to_string()))
}

pub fn val_to_rust_string(ptr: *mut RlVal) -> String {
    if ptr.is_null() {
        return "nothing".to_string();
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Nothing => "nothing".to_string(),
            RlPayload::Int(i) => i.to_string(),
            RlPayload::Float(f) => {
                if f.fract() == 0.0 {
                    format!("{:.1}", f)
                } else {
                    f.to_string()
                }
            }
            RlPayload::Bool(b) => b.to_string(),
            RlPayload::Char(c) => c.to_string(),
            RlPayload::Text(s) => s.clone(),
            RlPayload::List(m) => {
                let items = m.lock().unwrap();
                let parts: Vec<String> = items.iter().map(|&p| format_nested(p)).collect();
                format!("[{}]", parts.join(", "))
            }
            RlPayload::Map(m) => {
                let entries = m.lock().unwrap();
                let parts: Vec<String> = entries
                    .iter()
                    .map(|(_, k, v)| format!("{}: {}", format_nested(*k), format_nested(*v)))
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            RlPayload::Set(m) => {
                let entries = m.lock().unwrap();
                let parts: Vec<String> = entries.iter().map(|(_, v)| format_nested(*v)).collect();
                format!("#{{{}}}", parts.join(", "))
            }
            RlPayload::Object { class_id, .. } => format!("<object #{}>", class_id),
            RlPayload::Closure { .. } => "<function>".to_string(),
            RlPayload::Error { message, .. } => format!("Error({})", message),
        }
    }
}

fn format_nested(ptr: *mut RlVal) -> String {
    if ptr.is_null() {
        return "nothing".to_string();
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Text(s) => format!("\"{}\"", s),
            RlPayload::Char(c) => format!("'{}'", c),
            _ => val_to_rust_string(ptr),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_say(ptr: *mut RlVal) {
    let s = val_to_rust_string(ptr);
    println!("{}", s);
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_ask(prompt_ptr: *mut RlVal) -> *mut RlVal {
    let prompt = val_to_rust_string(prompt_ptr);
    if !prompt.is_empty() {
        print!("{} ", prompt);
        let _ = io::stdout().flush();
    }
    let mut line = String::new();
    let _ = io::stdin().lock().read_line(&mut line);
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    make_text(&line)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_from_cstr(ptr: *const c_char) -> *mut RlVal {
    if ptr.is_null() {
        return make_text("");
    }
    unsafe {
        let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        make_text(&s)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_concat(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    let sa = val_to_rust_string(a);
    let sb = val_to_rust_string(b);
    make_text(&(sa + &sb))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_eq(a: *mut RlVal, b: *mut RlVal) -> i8 {
    i8::from(val_to_rust_string(a) == val_to_rust_string(b))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_len(a: *mut RlVal) -> i64 {
    val_to_rust_string(a).chars().count() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_char_at(a: *mut RlVal, idx: i64) -> i64 {
    let s = val_to_rust_string(a);
    if idx < 0 {
        return 0;
    }
    s.chars().nth(idx as usize).map(|c| c as i64).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_slice(a: *mut RlVal, start: i64, end: i64) -> *mut RlVal {
    let chars: Vec<char> = val_to_rust_string(a).chars().collect();
    let len = chars.len() as i64;
    let s = start.max(0).min(len) as usize;
    let e = if end < 0 { len } else { end.min(len) }.max(s as i64) as usize;
    let out: String = chars[s..e].iter().collect();
    make_text(&out)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_chars(a: *mut RlVal) -> *mut RlVal {
    let s = val_to_rust_string(a);
    let items: Vec<*mut RlVal> = s
        .chars()
        .map(|c| alloc_val(RlKind::Char, 0, RlPayload::Char(c)))
        .collect();
    alloc_val(RlKind::List, 0, RlPayload::List(Mutex::new(items)))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_contains_char_or_str(hay: *mut RlVal, needle: *mut RlVal) -> i8 {
    let h = val_to_rust_string(hay);
    let n = val_to_rust_string(needle);
    i8::from(h.contains(&n))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_upper(a: *mut RlVal) -> *mut RlVal {
    make_text(&val_to_rust_string(a).to_uppercase())
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_lower(a: *mut RlVal) -> *mut RlVal {
    make_text(&val_to_rust_string(a).to_lowercase())
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_trim(a: *mut RlVal) -> *mut RlVal {
    make_text(val_to_rust_string(a).trim())
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_to_int(a: *mut RlVal) -> i64 {
    let s = val_to_rust_string(a);
    match s.trim().parse::<i64>() {
        Ok(v) => v,
        Err(_) => {
            set_error(2, format!("Cannot convert \"{}\" to an integer.", s));
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_str_to_float(a: *mut RlVal) -> f64 {
    let s = val_to_rust_string(a);
    match s.trim().parse::<f64>() {
        Ok(v) => v,
        Err(_) => {
            set_error(2, format!("Cannot convert \"{}\" to a decimal.", s));
            0.0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_int_to_str(v: i64) -> *mut RlVal {
    make_text(&v.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_float_to_str(v: f64) -> *mut RlVal {
    if v.fract() == 0.0 {
        make_text(&format!("{:.1}", v))
    } else {
        make_text(&v.to_string())
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_bool_to_str(v: i8) -> *mut RlVal {
    make_text(if v != 0 { "true" } else { "false" })
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_chr(code: i64) -> i64 {
    if u32::try_from(code).ok().and_then(char::from_u32).is_some() {
        code
    } else {
        set_error(2, format!("Invalid Unicode scalar value: {code}."));
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_char_to_str(v: i64) -> *mut RlVal {
    let c = char::from_u32(v as u32).unwrap_or('\0');
    make_text(&c.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_val_to_str(ptr: *mut RlVal) -> *mut RlVal {
    make_text(&val_to_rust_string(ptr))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_box_int(v: i64) -> *mut RlVal {
    alloc_val(RlKind::Int, 0, RlPayload::Int(v))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_box_float(v: f64) -> *mut RlVal {
    alloc_val(RlKind::Float, 0, RlPayload::Float(v))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_box_bool(v: i8) -> *mut RlVal {
    alloc_val(RlKind::Bool, 0, RlPayload::Bool(v != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_box_char(v: i64) -> *mut RlVal {
    alloc_val(
        RlKind::Char,
        0,
        RlPayload::Char(char::from_u32(v as u32).unwrap_or('\0')),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_box_nothing() -> *mut RlVal {
    alloc_val(RlKind::Nothing, 0, RlPayload::Nothing)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_unbox_int(ptr: *mut RlVal) -> i64 {
    if ptr.is_null() {
        return 0;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Int(i) => *i,
            RlPayload::Float(f) => *f as i64,
            RlPayload::Bool(b) => i64::from(*b),
            RlPayload::Char(c) => *c as i64,
            _ => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_unbox_float(ptr: *mut RlVal) -> f64 {
    if ptr.is_null() {
        return 0.0;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Float(f) => *f,
            RlPayload::Int(i) => *i as f64,
            _ => 0.0,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_unbox_bool(ptr: *mut RlVal) -> i8 {
    rl_any_to_bool(ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_unbox_char(ptr: *mut RlVal) -> i64 {
    if ptr.is_null() {
        return 0;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Char(c) => *c as i64,
            RlPayload::Int(i) => *i,
            _ => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_to_int(ptr: *mut RlVal) -> i64 {
    if ptr.is_null() {
        set_error(2, "Cannot convert nothing to integer.");
        return 0;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Int(i) => *i,
            RlPayload::Float(f) => *f as i64,
            RlPayload::Bool(b) => i64::from(*b),
            RlPayload::Char(c) => *c as i64,
            RlPayload::Text(s) => match s.trim().parse::<i64>() {
                Ok(v) => v,
                Err(_) => {
                    set_error(2, format!("Cannot convert \"{}\" to an integer.", s));
                    0
                }
            },
            _ => {
                set_error(2, "Value cannot be converted to integer.");
                0
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_to_float(ptr: *mut RlVal) -> f64 {
    if ptr.is_null() {
        return 0.0;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Float(f) => *f,
            RlPayload::Int(i) => *i as f64,
            RlPayload::Text(s) => s.trim().parse::<f64>().unwrap_or(0.0),
            _ => 0.0,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_to_bool(ptr: *mut RlVal) -> i8 {
    if ptr.is_null() {
        return 0;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Nothing => 0,
            RlPayload::Bool(b) => i8::from(*b),
            RlPayload::Int(i) => i8::from(*i != 0),
            RlPayload::Float(f) => i8::from(*f != 0.0),
            RlPayload::Text(s) => i8::from(!s.is_empty()),
            _ => 1,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_add(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    if a.is_null() || b.is_null() {
        return rl_box_nothing();
    }
    unsafe {
        match (&(*a).payload, &(*b).payload) {
            (RlPayload::Int(x), RlPayload::Int(y)) => rl_box_int(x.wrapping_add(*y)),
            (RlPayload::Float(x), RlPayload::Float(y)) => rl_box_float(x + y),
            (RlPayload::Int(x), RlPayload::Float(y)) => rl_box_float(*x as f64 + y),
            (RlPayload::Float(x), RlPayload::Int(y)) => rl_box_float(x + *y as f64),
            (RlPayload::Text(x), RlPayload::Text(y)) => make_text(&(x.clone() + y)),
            _ => {
                set_error(3, "Incompatible operands for `+`.");
                rl_box_nothing()
            }
        }
    }
}

fn numeric_op(
    a: *mut RlVal,
    b: *mut RlVal,
    op: &str,
    integer: impl FnOnce(i64, i64) -> i64,
    decimal: impl FnOnce(f64, f64) -> f64,
) -> *mut RlVal {
    if !a.is_null() && !b.is_null() {
        unsafe {
            match (&(*a).payload, &(*b).payload) {
                (RlPayload::Int(x), RlPayload::Int(y)) => return rl_box_int(integer(*x, *y)),
                (RlPayload::Float(x), RlPayload::Float(y)) => return rl_box_float(decimal(*x, *y)),
                (RlPayload::Float(x), RlPayload::Int(y)) => {
                    return rl_box_float(decimal(*x, *y as f64));
                }
                (RlPayload::Int(x), RlPayload::Float(y)) => {
                    return rl_box_float(decimal(*x as f64, *y));
                }
                _ => {}
            }
        }
    }
    set_error(3, format!("Incompatible operands for `{op}`."));
    rl_box_nothing()
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_sub(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    numeric_op(a, b, "-", i64::wrapping_sub, |x, y| x - y)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_mul(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    numeric_op(a, b, "*", i64::wrapping_mul, |x, y| x * y)
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_div(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    numeric_op(
        a,
        b,
        "/",
        |x, y| rl_int_div(x, y),
        |x, y| rl_float_div(x, y),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_mod(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    numeric_op(
        a,
        b,
        "%",
        |x, y| rl_int_mod(x, y),
        |x, y| rl_float_mod(x, y),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_eq(a: *mut RlVal, b: *mut RlVal) -> i8 {
    i8::from(val_to_rust_string(a) == val_to_rust_string(b))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_any_lt(a: *mut RlVal, b: *mut RlVal) -> i8 {
    if a.is_null() || b.is_null() {
        return 0;
    }
    unsafe {
        match (&(*a).payload, &(*b).payload) {
            (RlPayload::Int(x), RlPayload::Int(y)) => i8::from(x < y),
            (RlPayload::Float(x), RlPayload::Float(y)) => i8::from(x < y),
            (RlPayload::Int(x), RlPayload::Float(y)) => i8::from((*x as f64) < *y),
            (RlPayload::Float(x), RlPayload::Int(y)) => i8::from(*x < *y as f64),
            _ => i8::from(val_to_rust_string(a) < val_to_rust_string(b)),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_assert(cond: i8, msg_ptr: *mut RlVal) {
    if cond == 0 {
        let msg = val_to_rust_string(msg_ptr);
        set_error(5, format!("Assertion failed: {}", msg));
    }
}

pub fn make_cstr_ptr(s: &str) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

pub fn get_cli_args() -> Vec<String> {
    CLI_ARGS.with(|cell| cell.borrow().clone())
}

#[allow(dead_code)]
pub fn _db_store() -> &'static Mutex<HashMap<i64, (String, HashMap<String, String>)>> {
    static STORE: std::sync::OnceLock<Mutex<HashMap<i64, (String, HashMap<String, String>)>>> =
        std::sync::OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

// Division in generated code must use the language's error path rather than
// a hardware trap, including the signed minimum divided by minus one.
fn arithmetic_error(divisor: i64) -> i64 {
    set_error(
        4,
        if divisor == 0 {
            "Division by zero."
        } else {
            "Integer division overflow."
        },
    );
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_int_div(x: i64, y: i64) -> i64 {
    x.checked_div(y).unwrap_or_else(|| arithmetic_error(y))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_int_mod(x: i64, y: i64) -> i64 {
    x.checked_rem(y).unwrap_or_else(|| arithmetic_error(y))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_float_div(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        arithmetic_error(0) as f64
    } else {
        x / y
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_float_mod(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        arithmetic_error(0) as f64
    } else {
        x % y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn division_errors_are_catchable_and_consumed_once() {
        assert_eq!(rl_int_div(-7, 3), -2);
        assert_eq!(rl_int_mod(-7, 3), -1);
        assert_eq!(rl_float_mod(5.5, 2.0), 1.5);
        assert_eq!(rl_has_error(), 0);
        for op in [rl_int_div, rl_int_mod] {
            for divisor in [0, -1] {
                assert_eq!(op(i64::MIN, divisor), 0);
                assert_eq!(rl_has_error(), 1);
                rl_release(rl_take_error());
                assert_eq!(rl_has_error(), 0);
            }
        }
        assert_eq!(rl_float_div(2.0, -0.0), 0.0);
        let err = rl_take_error();
        assert!(val_to_rust_string(err).contains("Division by zero"));
        rl_release(err);
    }
    #[test]
    fn unicode_scalar_validation_and_thread_ids() {
        assert_eq!(rl_chr(0x1f680), 0x1f680);
        for invalid in [-1, 0xd800, 0x110000, 0x100000041] {
            assert_eq!(rl_chr(invalid), 0);
            assert_eq!(rl_has_error(), 1);
            rl_release(rl_take_error());
        }
        let id = stdlib::rl_std_thread_current_id();
        assert_eq!(id, stdlib::rl_std_thread_current_id());
        assert_ne!(
            id,
            std::thread::spawn(|| stdlib::rl_std_thread_current_id())
                .join()
                .unwrap()
        );
    }

    #[test]
    fn ranges_stop_on_step_overflow() {
        for (start, end, step) in [(i64::MAX - 1, i64::MAX, 2), (i64::MIN + 1, i64::MIN, -2)] {
            let range = collections::rl_range(start, end, step);
            assert_eq!(collections::rl_list_len(range), 1);
            rl_release(range);
        }
    }
}
