use crate::collections::{rl_list_new, rl_list_push, rl_map_new, rl_map_set};
use crate::{
    _db_store, EXIT_CODE, RlPayload, RlVal, get_cli_args, make_text, rl_box_bool, rl_box_float,
    rl_box_int, rl_box_nothing, rl_release, set_error, val_to_rust_string,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---- math ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_abs(x: f64) -> f64 {
    x.abs()
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_sqrt(x: f64) -> f64 {
    x.sqrt()
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_pow(b: f64, e: f64) -> f64 {
    b.powf(e)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_sin(x: f64) -> f64 {
    x.sin()
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_cos(x: f64) -> f64 {
    x.cos()
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_tan(x: f64) -> f64 {
    x.tan()
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_floor(x: f64) -> i64 {
    x.floor() as i64
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_ceil(x: f64) -> i64 {
    x.ceil() as i64
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_round(x: f64) -> i64 {
    x.round() as i64
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_min(a: f64, b: f64) -> f64 {
    a.min(b)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_max(a: f64, b: f64) -> f64 {
    a.max(b)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_math_pi() -> f64 {
    std::f64::consts::PI
}

// ---- text ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_upper(s: *mut RlVal) -> *mut RlVal {
    make_text(&val_to_rust_string(s).to_uppercase())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_lower(s: *mut RlVal) -> *mut RlVal {
    make_text(&val_to_rust_string(s).to_lowercase())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_trim(s: *mut RlVal) -> *mut RlVal {
    make_text(val_to_rust_string(s).trim())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_split(s: *mut RlVal, sep: *mut RlVal) -> *mut RlVal {
    let out = rl_list_new();
    let sv = val_to_rust_string(s);
    let sp = val_to_rust_string(sep);
    for part in sv.split(&sp) {
        push_owned(out, make_text(part));
    }
    out
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_join(list: *mut RlVal, sep: *mut RlVal) -> *mut RlVal {
    let sp = val_to_rust_string(sep);
    let mut parts = Vec::new();
    if !list.is_null() {
        unsafe {
            if let RlPayload::List(m) = &(*list).payload {
                for &item in m.lock().unwrap().iter() {
                    parts.push(val_to_rust_string(item));
                }
            }
        }
    }
    make_text(&parts.join(&sp))
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_contains(s: *mut RlVal, sub: *mut RlVal) -> i8 {
    i8::from(val_to_rust_string(s).contains(&val_to_rust_string(sub)))
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_replace(
    s: *mut RlVal,
    from: *mut RlVal,
    to: *mut RlVal,
) -> *mut RlVal {
    make_text(&val_to_rust_string(s).replace(&val_to_rust_string(from), &val_to_rust_string(to)))
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_starts_with(s: *mut RlVal, prefix: *mut RlVal) -> i8 {
    i8::from(val_to_rust_string(s).starts_with(&val_to_rust_string(prefix)))
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_ends_with(s: *mut RlVal, suffix: *mut RlVal) -> i8 {
    i8::from(val_to_rust_string(s).ends_with(&val_to_rust_string(suffix)))
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_text_length(s: *mut RlVal) -> i64 {
    val_to_rust_string(s).chars().count() as i64
}

// ---- file ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_file_read(path: *mut RlVal) -> *mut RlVal {
    let p = val_to_rust_string(path);
    match fs::read_to_string(&p) {
        Ok(content) => make_text(&content),
        Err(e) => {
            set_error(10, format!("Failed to read '{}': {}", p, e));
            make_text("")
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_file_write(path: *mut RlVal, content: *mut RlVal) -> i8 {
    let p = val_to_rust_string(path);
    let c = val_to_rust_string(content);
    match fs::write(&p, c) {
        Ok(_) => 1,
        Err(e) => {
            set_error(10, format!("Failed to write '{}': {}", p, e));
            0
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_file_append(path: *mut RlVal, content: *mut RlVal) -> i8 {
    let p = val_to_rust_string(path);
    let c = val_to_rust_string(content);
    match fs::OpenOptions::new().create(true).append(true).open(&p) {
        Ok(mut f) => match f.write_all(c.as_bytes()) {
            Ok(_) => 1,
            Err(e) => {
                set_error(10, format!("Failed to append '{}': {}", p, e));
                0
            }
        },
        Err(e) => {
            set_error(10, format!("Failed to open '{}': {}", p, e));
            0
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_file_exists(path: *mut RlVal) -> i8 {
    i8::from(Path::new(&val_to_rust_string(path)).exists())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_file_delete(path: *mut RlVal) -> i8 {
    let p = val_to_rust_string(path);
    i8::from(fs::remove_file(&p).is_ok() || fs::remove_dir_all(&p).is_ok())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_file_list_dir(path: *mut RlVal) -> *mut RlVal {
    let out = rl_list_new();
    let p = val_to_rust_string(path);
    if let Ok(rd) = fs::read_dir(&p) {
        for entry in rd.flatten() {
            push_owned(out, make_text(&entry.file_name().to_string_lossy()));
        }
    }
    out
}

// ---- path ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_path_join(a: *mut RlVal, b: *mut RlVal) -> *mut RlVal {
    let joined = Path::new(&val_to_rust_string(a)).join(val_to_rust_string(b));
    make_text(&joined.to_string_lossy())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_path_basename(p: *mut RlVal) -> *mut RlVal {
    let s = val_to_rust_string(p);
    let name = Path::new(&s)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    make_text(&name)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_path_dirname(p: *mut RlVal) -> *mut RlVal {
    let s = val_to_rust_string(p);
    let dir = Path::new(&s)
        .parent()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    make_text(&dir)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_path_extension(p: *mut RlVal) -> *mut RlVal {
    let s = val_to_rust_string(p);
    let ext = Path::new(&s)
        .extension()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    make_text(&ext)
}

// ---- json ----
// Collection insertion retains its argument. Relinquish our temporary.
fn push_owned(list: *mut RlVal, item: *mut RlVal) {
    rl_list_push(list, item);
    rl_release(item);
}

fn rl_to_json(ptr: *mut RlVal) -> serde_json::Value {
    if ptr.is_null() {
        return serde_json::Value::Null;
    }
    unsafe {
        match &(*ptr).payload {
            RlPayload::Nothing => serde_json::Value::Null,
            RlPayload::Int(i) => serde_json::json!(*i),
            RlPayload::Float(f) => serde_json::json!(*f),
            RlPayload::Bool(b) => serde_json::json!(*b),
            RlPayload::Char(c) => serde_json::json!(c.to_string()),
            RlPayload::Text(s) => serde_json::json!(s),
            RlPayload::List(m) => {
                let items = m.lock().unwrap();
                serde_json::Value::Array(items.iter().map(|&p| rl_to_json(p)).collect())
            }
            RlPayload::Map(m) => {
                let entries = m.lock().unwrap();
                let mut obj = serde_json::Map::new();
                for (k, _, v) in entries.iter() {
                    obj.insert(k.clone(), rl_to_json(*v));
                }
                serde_json::Value::Object(obj)
            }
            _ => serde_json::Value::String(val_to_rust_string(ptr)),
        }
    }
}

fn json_to_rl(v: &serde_json::Value) -> *mut RlVal {
    match v {
        serde_json::Value::Null => rl_box_nothing(),
        serde_json::Value::Bool(b) => rl_box_bool(i8::from(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                rl_box_int(i)
            } else {
                rl_box_float(n.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(s) => make_text(s),
        serde_json::Value::Array(arr) => {
            let list = rl_list_new();
            for item in arr {
                push_owned(list, json_to_rl(item));
            }
            list
        }
        serde_json::Value::Object(obj) => {
            let map = rl_map_new();
            for (k, val) in obj {
                let key = make_text(k);
                let value = json_to_rl(val);
                rl_map_set(map, key, value);
                rl_release(key);
                rl_release(value);
            }
            map
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_std_json_encode(val: *mut RlVal) -> *mut RlVal {
    let j = rl_to_json(val);
    make_text(&j.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_std_json_decode(raw: *mut RlVal) -> *mut RlVal {
    let s = val_to_rust_string(raw);
    match serde_json::from_str::<serde_json::Value>(&s) {
        Ok(v) => json_to_rl(&v),
        Err(e) => {
            set_error(11, format!("Invalid JSON: {}", e));
            rl_box_nothing()
        }
    }
}

// ---- time ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_time_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_time_now_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_time_sleep_ms(ms: i64) {
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms as u64));
    }
}

// ---- random ----
static RNG_STATE: AtomicU64 = AtomicU64::new(0);
fn next_u64() -> u64 {
    let mut cur = RNG_STATE.load(Ordering::Relaxed);
    if cur == 0 {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        cur = seed | 1;
    }
    let next = cur ^ (cur << 13);
    let next = next ^ (next >> 7);
    let next = next ^ (next << 17);
    RNG_STATE.store(next, Ordering::Relaxed);
    next
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_random_int(min: i64, max: i64) -> i64 {
    if max <= min {
        return min;
    }
    let span = (max - min + 1) as u64;
    min + (next_u64() % span) as i64
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_random_float() -> f64 {
    (next_u64() as f64) / (u64::MAX as f64)
}

// ---- crypto ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_crypto_sha256(data: *mut RlVal) -> *mut RlVal {
    let s = val_to_rust_string(data);
    let mut hasher = Sha256::new();
    hasher.update(s.as_bytes());
    make_text(&hex::encode(hasher.finalize()))
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_crypto_hex_encode(data: *mut RlVal) -> *mut RlVal {
    make_text(&hex::encode(val_to_rust_string(data).as_bytes()))
}

// ---- process ----
fn extract_string_list(list: *mut RlVal) -> Vec<String> {
    let mut out = Vec::new();
    if !list.is_null() {
        unsafe {
            if let RlPayload::List(m) = &(*list).payload {
                for &p in m.lock().unwrap().iter() {
                    out.push(val_to_rust_string(p));
                }
            }
        }
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_std_process_run(cmd: *mut RlVal, args: *mut RlVal) -> i64 {
    let c = val_to_rust_string(cmd);
    let a = extract_string_list(args);
    match Command::new(&c).args(&a).status() {
        Ok(st) => st.code().unwrap_or(-1) as i64,
        Err(e) => {
            set_error(12, format!("Failed to run '{}': {}", c, e));
            -1
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_process_capture(cmd: *mut RlVal, args: *mut RlVal) -> *mut RlVal {
    let c = val_to_rust_string(cmd);
    let a = extract_string_list(args);
    match Command::new(&c).args(&a).output() {
        Ok(out) => make_text(&String::from_utf8_lossy(&out.stdout)),
        Err(e) => {
            set_error(12, format!("Failed to capture '{}': {}", c, e));
            make_text("")
        }
    }
}

// ---- system ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_system_env(key: *mut RlVal) -> *mut RlVal {
    make_text(&std::env::var(val_to_rust_string(key)).unwrap_or_default())
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_system_set_env(key: *mut RlVal, val: *mut RlVal) {
    unsafe {
        std::env::set_var(val_to_rust_string(key), val_to_rust_string(val));
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_system_os() -> *mut RlVal {
    make_text(std::env::consts::OS)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_system_arch() -> *mut RlVal {
    make_text(std::env::consts::ARCH)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_system_args() -> *mut RlVal {
    let out = rl_list_new();
    for a in get_cli_args() {
        push_owned(out, make_text(&a));
    }
    out
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_system_exit(code: i64) {
    EXIT_CODE.store(code as i32, Ordering::Relaxed);
    std::process::exit(code as i32);
}

// ---- network ----
fn sockets() -> &'static Mutex<HashMap<i64, TcpStream>> {
    static SOCKS: std::sync::OnceLock<Mutex<HashMap<i64, TcpStream>>> = std::sync::OnceLock::new();
    SOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

#[unsafe(no_mangle)]
pub extern "C" fn rl_std_network_tcp_connect(addr: *mut RlVal) -> i64 {
    let a = val_to_rust_string(addr);
    match TcpStream::connect(&a) {
        Ok(stream) => {
            let id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed) as i64;
            sockets().lock().unwrap().insert(id, stream);
            id
        }
        Err(e) => {
            set_error(13, format!("TCP connect failed to '{}': {}", a, e));
            -1
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_network_tcp_send(handle: i64, data: *mut RlVal) -> i64 {
    let d = val_to_rust_string(data);
    if let Some(stream) = sockets().lock().unwrap().get_mut(&handle) {
        return stream.write(d.as_bytes()).map(|n| n as i64).unwrap_or(-1);
    }
    -1
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_network_tcp_recv(handle: i64) -> *mut RlVal {
    if let Some(stream) = sockets().lock().unwrap().get_mut(&handle) {
        let mut buf = [0u8; 4096];
        if let Ok(n) = stream.read(&mut buf) {
            return make_text(&String::from_utf8_lossy(&buf[..n]));
        }
    }
    make_text("")
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_network_tcp_close(handle: i64) {
    sockets().lock().unwrap().remove(&handle);
}

// ---- web ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_web_get(url: *mut RlVal) -> *mut RlVal {
    let u = val_to_rust_string(url);
    let stripped = u.strip_prefix("http://").unwrap_or(&u);
    let (host_port, path) = match stripped.find('/') {
        Some(idx) => (&stripped[..idx], &stripped[idx..]),
        None => (stripped, "/"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{}:80", host_port)
    };
    match TcpStream::connect(&addr) {
        Ok(mut stream) => {
            let req = format!(
                "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
                path, host_port
            );
            let _ = stream.write_all(req.as_bytes());
            let mut resp = String::new();
            let _ = stream.read_to_string(&mut resp);
            if let Some(pos) = resp.find("\r\n\r\n") {
                make_text(&resp[pos + 4..])
            } else {
                make_text(&resp)
            }
        }
        Err(e) => {
            set_error(14, format!("HTTP GET failed for '{}': {}", u, e));
            make_text("")
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_std_web_post(url: *mut RlVal, body: *mut RlVal) -> *mut RlVal {
    let u = val_to_rust_string(url);
    let b = val_to_rust_string(body);
    let stripped = u.strip_prefix("http://").unwrap_or(&u);
    let (host_port, path) = match stripped.find('/') {
        Some(idx) => (&stripped[..idx], &stripped[idx..]),
        None => (stripped, "/"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{}:80", host_port)
    };
    match TcpStream::connect(&addr) {
        Ok(mut stream) => {
            let req = format!(
                "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                path,
                host_port,
                b.len(),
                b
            );
            let _ = stream.write_all(req.as_bytes());
            let mut resp = String::new();
            let _ = stream.read_to_string(&mut resp);
            if let Some(pos) = resp.find("\r\n\r\n") {
                make_text(&resp[pos + 4..])
            } else {
                make_text(&resp)
            }
        }
        Err(e) => {
            set_error(14, format!("HTTP POST failed for '{}': {}", u, e));
            make_text("")
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_std_web_serve_once(addr: *mut RlVal, body: *mut RlVal) {
    let a = val_to_rust_string(addr);
    let b = val_to_rust_string(body);
    if let Ok(listener) = TcpListener::bind(&a) {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{}",
                b.len(),
                b
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    }
}

// ---- database (file-backed JSON KV database) ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_database_open(path: *mut RlVal) -> i64 {
    let p = val_to_rust_string(path);
    let map: HashMap<String, String> = if Path::new(&p).exists() {
        fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        HashMap::new()
    };
    let id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed) as i64;
    _db_store().lock().unwrap().insert(id, (p, map));
    id
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_database_set(db: i64, key: *mut RlVal, val: *mut RlVal) -> i8 {
    let k = val_to_rust_string(key);
    let v = val_to_rust_string(val);
    let mut store = _db_store().lock().unwrap();
    if let Some((path, map)) = store.get_mut(&db) {
        map.insert(k, v);
        if let Ok(json) = serde_json::to_string_pretty(map) {
            let _ = fs::write(path, json);
        }
        return 1;
    }
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_database_get(db: i64, key: *mut RlVal) -> *mut RlVal {
    let k = val_to_rust_string(key);
    let store = _db_store().lock().unwrap();
    if let Some((_, map)) = store.get(&db) {
        return make_text(map.get(&k).map(|s| s.as_str()).unwrap_or(""));
    }
    make_text("")
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_database_close(db: i64) {
    _db_store().lock().unwrap().remove(&db);
}

// ---- thread / async / test / core / list / map / set ----
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_thread_current_id() -> i64 {
    thread_local! {
        static THREAD_ID: i64 = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed) as i64;
    }
    THREAD_ID.with(|id| *id)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_thread_sleep_ms(ms: i64) {
    rl_std_time_sleep_ms(ms);
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_async_yield_now() {
    std::thread::yield_now();
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_test_assert_eq(actual: *mut RlVal, expected: *mut RlVal) {
    let a = val_to_rust_string(actual);
    let e = val_to_rust_string(expected);
    if a != e {
        set_error(5, format!("Assertion failed: expected {}, got {}", e, a));
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_test_assert_true(cond: i8, msg: *mut RlVal) {
    if cond == 0 {
        let m = if msg.is_null() {
            "Expected true".to_string()
        } else {
            val_to_rust_string(msg)
        };
        set_error(5, format!("Assertion failed: {}", m));
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_list_push(l: *mut RlVal, v: *mut RlVal) {
    crate::collections::rl_list_push(l, v);
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_list_pop(l: *mut RlVal) -> *mut RlVal {
    crate::collections::rl_list_pop(l)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_list_len(l: *mut RlVal) -> i64 {
    crate::collections::rl_list_len(l)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_map_has(m: *mut RlVal, k: *mut RlVal) -> i8 {
    crate::collections::rl_map_has(m, k)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_map_keys(m: *mut RlVal) -> *mut RlVal {
    crate::collections::rl_map_keys(m)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_map_remove(m: *mut RlVal, k: *mut RlVal) -> i8 {
    crate::collections::rl_map_remove(m, k)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_set_add(s: *mut RlVal, v: *mut RlVal) -> i8 {
    crate::collections::rl_set_add(s, v)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_set_has(s: *mut RlVal, v: *mut RlVal) -> i8 {
    crate::collections::rl_set_has(s, v)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_set_len(s: *mut RlVal) -> i64 {
    crate::collections::rl_set_len(s)
}
#[unsafe(no_mangle)]
pub extern "C" fn rl_std_core_version() -> *mut RlVal {
    make_text("0.1.0-alpha.1")
}
