//! Just enough Objective-C runtime for AppKit and WebKit, after Keycaps' objc.rs.
//! Arguments must have the exact C type of the method (`isize` for NSInteger, `f64` for CGFloat).

use std::ffi::{CStr, CString, c_char, c_void};

pub type Id = *mut c_void;
pub type Sel = *const c_void;

/// NSRect.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// NSSize.
#[repr(C)]
#[derive(Default)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

/// NSPoint.
#[repr(C)]
#[derive(Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// NSRange.
#[repr(C)]
pub struct Range {
    pub location: usize,
    pub length: usize,
}

/// The start of a block's memory: enough to call one that takes an NSInteger.
#[repr(C)]
pub struct Block {
    _isa: *const c_void,
    _flags: i32,
    _reserved: i32,
    pub invoke: unsafe extern "C" fn(*mut Block, isize),
}

#[link(name = "AppKit", kind = "framework")]
#[link(name = "WebKit", kind = "framework")]
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_msgSendSuper();
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(cls: Id);
    fn class_addMethod(cls: Id, sel: Sel, imp: *const c_void, types: *const c_char) -> bool;
    fn objc_setAssociatedObject(object: Id, key: *const c_void, value: Id, policy: usize);
    fn objc_getAssociatedObject(object: Id, key: *const c_void) -> Id;
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
}

pub fn class(name: &CStr) -> Id {
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn sel(name: &CStr) -> Sel {
    unsafe { sel_registerName(name.as_ptr()) }
}

macro_rules! send {
    ($name:ident $(, $a:ident: $t:ident)*) => {
        pub unsafe fn $name<$($t,)* R>(o: Id, s: &CStr $(, $a: $t)*) -> R {
            unsafe {
                let f: unsafe extern "C" fn(Id, Sel $(, $t)*) -> R = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
                f(o, sel(s) $(, $a)*)
            }
        }
    };
}
send!(send0);
send!(send1, a: A);
send!(send2, a: A, b: B);
send!(send3, a: A, b: B, c: C);
send!(send4, a: A, b: B, c: C, d: D);

/// The receiver and superclass `objc_msgSendSuper` needs.
#[repr(C)]
pub struct Super {
    pub receiver: Id,
    pub superclass: Id,
}

/// Sends a message to an object's superclass implementation.
pub unsafe fn send_super1<A, R>(sup: &Super, s: &CStr, a: A) -> R {
    unsafe {
        let f: unsafe extern "C" fn(*const Super, Sel, A) -> R = std::mem::transmute(objc_msgSendSuper as unsafe extern "C" fn());
        f(sup, sel(s), a)
    }
}

/// An autoreleased NSString.
pub fn ns(s: &str) -> Id {
    let c = CString::new(s).unwrap_or_default();
    unsafe { send1(class(c"NSString"), c"stringWithUTF8String:", c.as_ptr()) }
}

/// The text of an NSString, empty for nil.
pub fn string(s: Id) -> String {
    let p: *const c_char = unsafe { send0(s, c"UTF8String") };
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// Registers a subclass of `superclass` with the given methods, each (selector, function,
/// Objective-C type encoding).
pub fn subclass(superclass: &CStr, name: &CStr, methods: &[(&CStr, *const c_void, &CStr)]) {
    unsafe {
        let cls = objc_allocateClassPair(class(superclass), name.as_ptr(), 0);
        for (s, f, types) in methods {
            class_addMethod(cls, sel(s), *f, types.as_ptr());
        }
        objc_registerClassPair(cls);
    }
}

/// Keeps `value` with `object` under `key`, retained for as long as `object` lives.
pub fn keep(object: Id, key: &CStr, value: Id) {
    unsafe { objc_setAssociatedObject(object, sel(key), value, 1) } // OBJC_ASSOCIATION_RETAIN_NONATOMIC
}

/// Keeps `value` with `object` under `key` without retaining it. Use when `object` must not
/// keep `value` alive, for example to walk back from a web view to its document.
pub fn keep_unretained(object: Id, key: &CStr, value: Id) {
    unsafe { objc_setAssociatedObject(object, sel(key), value, 0) } // OBJC_ASSOCIATION_ASSIGN
}

/// What `keep` left with `object` under `key`, or nil.
pub fn kept(object: Id, key: &CStr) -> Id {
    unsafe { objc_getAssociatedObject(object, sel(key)) }
}
