use crate::{
    RlKind, RlPayload, RlVal, alloc_val, rl_box_int, rl_box_nothing, rl_release, rl_retain,
    set_error, val_to_rust_string,
};
use std::sync::Mutex;

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_new() -> *mut RlVal {
    alloc_val(RlKind::List, 0, RlPayload::List(Mutex::new(Vec::new())))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_push(list: *mut RlVal, item: *mut RlVal) {
    if list.is_null() {
        return;
    }
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            rl_retain(item);
            m.lock().unwrap().push(item);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_pop(list: *mut RlVal) -> *mut RlVal {
    if list.is_null() {
        return rl_box_nothing();
    }
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            m.lock().unwrap().pop().unwrap_or_else(|| rl_box_nothing())
        } else {
            rl_box_nothing()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_len(list: *mut RlVal) -> i64 {
    if list.is_null() {
        return 0;
    }
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            m.lock().unwrap().len() as i64
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_get(list: *mut RlVal, idx: i64) -> *mut RlVal {
    if list.is_null() {
        set_error(6, "List is null.");
        return rl_box_nothing();
    }
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            let items = m.lock().unwrap();
            let actual = if idx < 0 {
                items.len() as i64 + idx
            } else {
                idx
            };
            if actual < 0 || actual as usize >= items.len() {
                set_error(
                    6,
                    format!("List index {} out of bounds (length {}).", idx, items.len()),
                );
                return rl_box_nothing();
            }
            let ptr = items[actual as usize];
            rl_retain(ptr);
            ptr
        } else {
            rl_box_nothing()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_set(list: *mut RlVal, idx: i64, val: *mut RlVal) {
    if list.is_null() {
        return;
    }
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            let mut items = m.lock().unwrap();
            let actual = if idx < 0 {
                items.len() as i64 + idx
            } else {
                idx
            };
            if actual < 0 || actual as usize >= items.len() {
                set_error(
                    6,
                    format!("List index {} out of bounds (length {}).", idx, items.len()),
                );
                return;
            }
            rl_retain(val);
            let old = items[actual as usize];
            items[actual as usize] = val;
            rl_release(old);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_slice(list: *mut RlVal, start: i64, end: i64) -> *mut RlVal {
    let out = rl_list_new();
    if list.is_null() {
        return out;
    }
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            let items = m.lock().unwrap();
            let len = items.len() as i64;
            let s = start.max(0).min(len) as usize;
            let e = if end < 0 { len } else { end.min(len) }.max(s as i64) as usize;
            if let RlPayload::List(om) = &(*out).payload {
                let mut dst = om.lock().unwrap();
                for &item in &items[s..e] {
                    rl_retain(item);
                    dst.push(item);
                }
            }
        }
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_list_contains(list: *mut RlVal, needle: *mut RlVal) -> i8 {
    if list.is_null() {
        return 0;
    }
    let n_str = val_to_rust_string(needle);
    unsafe {
        if let RlPayload::List(m) = &(*list).payload {
            let items = m.lock().unwrap();
            return i8::from(items.iter().any(|&p| val_to_rust_string(p) == n_str));
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_range(start: i64, end: i64, step: i64) -> *mut RlVal {
    let out = rl_list_new();
    let step = if step == 0 { 1 } else { step };
    let mut items = Vec::new();
    let mut cur = start;
    if step > 0 {
        while cur < end {
            items.push(rl_box_int(cur));
            let Some(next) = cur.checked_add(step) else {
                break;
            };
            cur = next;
        }
    } else {
        while cur > end {
            items.push(rl_box_int(cur));
            let Some(next) = cur.checked_add(step) else {
                break;
            };
            cur = next;
        }
    }
    unsafe {
        if let RlPayload::List(m) = &(*out).payload {
            *m.lock().unwrap() = items;
        }
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_new() -> *mut RlVal {
    alloc_val(RlKind::Map, 0, RlPayload::Map(Mutex::new(Vec::new())))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_set(map: *mut RlVal, key: *mut RlVal, val: *mut RlVal) {
    if map.is_null() {
        return;
    }
    let kstr = val_to_rust_string(key);
    unsafe {
        if let RlPayload::Map(m) = &(*map).payload {
            let mut entries = m.lock().unwrap();
            rl_retain(key);
            rl_retain(val);
            for entry in entries.iter_mut() {
                if entry.0 == kstr {
                    let old_k = entry.1;
                    let old_v = entry.2;
                    entry.1 = key;
                    entry.2 = val;
                    rl_release(old_k);
                    rl_release(old_v);
                    return;
                }
            }
            entries.push((kstr, key, val));
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_get(map: *mut RlVal, key: *mut RlVal) -> *mut RlVal {
    if map.is_null() {
        return rl_box_nothing();
    }
    let kstr = val_to_rust_string(key);
    unsafe {
        if let RlPayload::Map(m) = &(*map).payload {
            let entries = m.lock().unwrap();
            for (ks, _, v) in entries.iter() {
                if ks == &kstr {
                    rl_retain(*v);
                    return *v;
                }
            }
        }
    }
    set_error(7, format!("Key \"{}\" not found in map.", kstr));
    rl_box_nothing()
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_has(map: *mut RlVal, key: *mut RlVal) -> i8 {
    if map.is_null() {
        return 0;
    }
    let kstr = val_to_rust_string(key);
    unsafe {
        if let RlPayload::Map(m) = &(*map).payload {
            let entries = m.lock().unwrap();
            return i8::from(entries.iter().any(|(ks, _, _)| ks == &kstr));
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_remove(map: *mut RlVal, key: *mut RlVal) -> i8 {
    if map.is_null() {
        return 0;
    }
    let kstr = val_to_rust_string(key);
    unsafe {
        if let RlPayload::Map(m) = &(*map).payload {
            let mut entries = m.lock().unwrap();
            if let Some(pos) = entries.iter().position(|(ks, _, _)| ks == &kstr) {
                let (_, ok, ov) = entries.remove(pos);
                rl_release(ok);
                rl_release(ov);
                return 1;
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_keys(map: *mut RlVal) -> *mut RlVal {
    let out = rl_list_new();
    if map.is_null() {
        return out;
    }
    unsafe {
        if let RlPayload::Map(m) = &(*map).payload {
            let entries = m.lock().unwrap();
            for (_, k, _) in entries.iter() {
                rl_list_push(out, *k);
            }
        }
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_map_len(map: *mut RlVal) -> i64 {
    if map.is_null() {
        return 0;
    }
    unsafe {
        if let RlPayload::Map(m) = &(*map).payload {
            m.lock().unwrap().len() as i64
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_set_new() -> *mut RlVal {
    alloc_val(RlKind::Set, 0, RlPayload::Set(Mutex::new(Vec::new())))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_set_add(set: *mut RlVal, val: *mut RlVal) -> i8 {
    if set.is_null() {
        return 0;
    }
    let key = val_to_rust_string(val);
    unsafe {
        if let RlPayload::Set(m) = &(*set).payload {
            let mut entries = m.lock().unwrap();
            if entries.iter().any(|(k, _)| k == &key) {
                return 0;
            }
            rl_retain(val);
            entries.push((key, val));
            return 1;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_set_has(set: *mut RlVal, val: *mut RlVal) -> i8 {
    if set.is_null() {
        return 0;
    }
    let key = val_to_rust_string(val);
    unsafe {
        if let RlPayload::Set(m) = &(*set).payload {
            return i8::from(m.lock().unwrap().iter().any(|(k, _)| k == &key));
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_set_len(set: *mut RlVal) -> i64 {
    if set.is_null() {
        return 0;
    }
    unsafe {
        if let RlPayload::Set(m) = &(*set).payload {
            m.lock().unwrap().len() as i64
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_set_to_list(set: *mut RlVal) -> *mut RlVal {
    let out = rl_list_new();
    if set.is_null() {
        return out;
    }
    unsafe {
        if let RlPayload::Set(m) = &(*set).payload {
            for (_, v) in m.lock().unwrap().iter() {
                rl_list_push(out, *v);
            }
        }
    }
    out
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_obj_new(class_id: i64, field_count: i64) -> *mut RlVal {
    let n = field_count.max(1) as usize;
    let fields: Vec<*mut RlVal> = (0..n).map(|_| rl_box_nothing()).collect();
    alloc_val(
        RlKind::Object,
        class_id as u32,
        RlPayload::Object {
            class_id,
            fields: Mutex::new(fields),
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_obj_get_field(obj: *mut RlVal, idx: i64) -> *mut RlVal {
    if obj.is_null() || idx < 0 {
        return rl_box_nothing();
    }
    unsafe {
        if let RlPayload::Object { fields, .. } = &(*obj).payload {
            let fs = fields.lock().unwrap();
            if let Some(&ptr) = fs.get(idx as usize) {
                rl_retain(ptr);
                return ptr;
            }
        }
    }
    rl_box_nothing()
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_obj_set_field(obj: *mut RlVal, idx: i64, val: *mut RlVal) {
    if obj.is_null() || idx < 0 {
        return;
    }
    unsafe {
        if let RlPayload::Object { fields, .. } = &(*obj).payload {
            let mut fs = fields.lock().unwrap();
            let i = idx as usize;
            while fs.len() <= i {
                fs.push(rl_box_nothing());
            }
            rl_retain(val);
            let old = fs[i];
            fs[i] = val;
            rl_release(old);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_closure_new(fn_ptr: usize, env: *mut RlVal, arity: i64) -> *mut RlVal {
    rl_retain(env);
    alloc_val(
        RlKind::Closure,
        0,
        RlPayload::Closure { fn_ptr, env, arity },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_closure_call0(cl: *mut RlVal) -> *mut RlVal {
    if cl.is_null() {
        return rl_box_nothing();
    }
    unsafe {
        if let RlPayload::Closure { fn_ptr, env, arity } = &(*cl).payload {
            if *arity != 0 || *fn_ptr == 0 {
                set_error(3, "Invalid closure or wrong number of arguments.");
                return rl_box_nothing();
            }
            let f: extern "C" fn(*mut RlVal) -> *mut RlVal = std::mem::transmute(*fn_ptr);
            return f(*env);
        }
    }
    rl_box_nothing()
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_closure_call1(cl: *mut RlVal, a0: *mut RlVal) -> *mut RlVal {
    if cl.is_null() {
        return rl_box_nothing();
    }
    unsafe {
        if let RlPayload::Closure { fn_ptr, env, arity } = &(*cl).payload {
            if *arity != 1 || *fn_ptr == 0 {
                set_error(3, "Invalid closure or wrong number of arguments.");
                return rl_box_nothing();
            }
            let f: extern "C" fn(*mut RlVal, *mut RlVal) -> *mut RlVal =
                std::mem::transmute(*fn_ptr);
            return f(*env, a0);
        }
    }
    rl_box_nothing()
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_closure_call2(cl: *mut RlVal, a0: *mut RlVal, a1: *mut RlVal) -> *mut RlVal {
    if cl.is_null() {
        return rl_box_nothing();
    }
    unsafe {
        if let RlPayload::Closure { fn_ptr, env, arity } = &(*cl).payload {
            if *arity != 2 || *fn_ptr == 0 {
                set_error(3, "Invalid closure or wrong number of arguments.");
                return rl_box_nothing();
            }
            let f: extern "C" fn(*mut RlVal, *mut RlVal, *mut RlVal) -> *mut RlVal =
                std::mem::transmute(*fn_ptr);
            return f(*env, a0, a1);
        }
    }
    rl_box_nothing()
}

// A closure owns its private environment for the entire call. Its bindings
// never change after initialization, so loads borrow the stored references.
#[unsafe(no_mangle)]
pub extern "C" fn rl_closure_capture(env: *mut RlVal, index: i64) -> *mut RlVal {
    if !env.is_null() {
        unsafe {
            if let RlPayload::List(values) = &(*env).payload {
                if let Some(value) = values.lock().unwrap().get(index as usize) {
                    return *value;
                }
            }
        }
    }
    set_error(6, "Missing closure capture.");
    std::ptr::null_mut()
}
