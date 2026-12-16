//! Integer arithmetic helpers for checked, wrapping and saturating operations.

use crate::core::object::kode_obj_new_class;

const INT_MIN: i64 = i64::MIN;

fn overflow_add(a: i64, b: i64) -> bool {
    let r = a.overflowing_add(b);
    r.1
}

fn overflow_sub(a: i64, b: i64) -> bool {
    a.overflowing_sub(b).1
}

fn overflow_mul(a: i64, b: i64) -> bool {
    a.overflowing_mul(b).1
}

fn overflow_neg(a: i64) -> bool {
    a == INT_MIN
}

#[no_mangle]
pub extern "C" fn kode_int_add_checked(a: i64, b: i64) -> i64 {
    if overflow_add(a, b) {
        crate::core::error::fatal(
            "integer overflow in `+`\n  hint: use wrapping_add or saturating_add",
        );
    }
    a.wrapping_add(b)
}

#[no_mangle]
pub extern "C" fn kode_int_sub_checked(a: i64, b: i64) -> i64 {
    if overflow_sub(a, b) {
        crate::core::error::fatal(
            "integer overflow in `-`\n  hint: use wrapping_sub or saturating_sub",
        );
    }
    a.wrapping_sub(b)
}

#[no_mangle]
pub extern "C" fn kode_int_mul_checked(a: i64, b: i64) -> i64 {
    if overflow_mul(a, b) {
        crate::core::error::fatal(
            "integer overflow in `*`\n  hint: use wrapping_mul or saturating_mul",
        );
    }
    a.wrapping_mul(b)
}

#[no_mangle]
pub extern "C" fn kode_int_neg_checked(a: i64) -> i64 {
    if overflow_neg(a) {
        crate::core::error::fatal(
            "integer overflow in unary `-`\n  hint: use wrapping_neg or saturating_neg",
        );
    }
    a.wrapping_neg()
}

// wrapping
#[no_mangle]
pub extern "C" fn kode_int_add_wrap(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}
#[no_mangle]
pub extern "C" fn kode_int_sub_wrap(a: i64, b: i64) -> i64 {
    a.wrapping_sub(b)
}
#[no_mangle]
pub extern "C" fn kode_int_mul_wrap(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b)
}
#[no_mangle]
pub extern "C" fn kode_int_neg_wrap(a: i64) -> i64 {
    a.wrapping_neg()
}

// saturating
#[no_mangle]
pub extern "C" fn kode_int_add_sat(a: i64, b: i64) -> i64 {
    a.saturating_add(b)
}
#[no_mangle]
pub extern "C" fn kode_int_sub_sat(a: i64, b: i64) -> i64 {
    a.saturating_sub(b)
}
#[no_mangle]
pub extern "C" fn kode_int_mul_sat(a: i64, b: i64) -> i64 {
    a.saturating_mul(b)
}
#[no_mangle]
pub extern "C" fn kode_int_neg_sat(a: i64) -> i64 {
    a.saturating_neg()
}

// checked optional helpers: return boxed pair or null
#[no_mangle]
pub unsafe extern "C" fn kode_int_add_checked_opt(
    a: i64,
    b: i64,
) -> *mut crate::core::object::Header {
    if overflow_add(a, b) {
        return std::ptr::null_mut();
    }
    let p = kode_obj_new_class(2, 0, 0, 0);
    *((p as *mut i64).add(5)) = a.wrapping_add(b);
    *((p as *mut i64).add(6)) = 1;
    p
}

#[no_mangle]
pub unsafe extern "C" fn kode_int_sub_checked_opt(
    a: i64,
    b: i64,
) -> *mut crate::core::object::Header {
    if overflow_sub(a, b) {
        return std::ptr::null_mut();
    }
    let p = kode_obj_new_class(2, 0, 0, 0);
    *((p as *mut i64).add(5)) = a.wrapping_sub(b);
    *((p as *mut i64).add(6)) = 1;
    p
}

#[no_mangle]
pub unsafe extern "C" fn kode_int_mul_checked_opt(
    a: i64,
    b: i64,
) -> *mut crate::core::object::Header {
    if overflow_mul(a, b) {
        return std::ptr::null_mut();
    }
    let p = kode_obj_new_class(2, 0, 0, 0);
    *((p as *mut i64).add(5)) = a.wrapping_mul(b);
    *((p as *mut i64).add(6)) = 1;
    p
}

#[no_mangle]
pub unsafe extern "C" fn kode_int_neg_checked_opt(a: i64) -> *mut crate::core::object::Header {
    if overflow_neg(a) {
        return std::ptr::null_mut();
    }
    let p = kode_obj_new_class(2, 0, 0, 0);
    *((p as *mut i64).add(5)) = a.wrapping_neg();
    *((p as *mut i64).add(6)) = 1;
    p
}

#[no_mangle]
pub extern "C" fn kode_int_overflow_div() -> ! {
    crate::core::error::fatal("integer overflow in `/`\n  hint: guard against INT_MIN / -1");
}
