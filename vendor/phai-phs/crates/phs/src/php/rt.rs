//! What code converted from PHP runs on (Phai Studio's docs/phs_blueprint.md พ4 ก4.1): objects,
//! classes, exceptions, static properties, and writing into arrays as PHP does. `phs convert` writes
//! each PHP function and method as a Rust function `fn(&Ctx, &mut [Value]) -> R` and a table of the
//! site's classes ([`ClassInfo`]); this module finds a method up the classes, makes objects, and
//! keeps what PHP keeps for one request.
//!
//! PHP's rules, from its manual:
//! - an array is a value: `$b = $a; $b[] = 1;` leaves `$a` alone (copied when written: `Arc::make_mut`);
//!   an object is a handle: `$b = $a; $b->x = 1;` changes the one object both name.
//! - `throw` is `Err(Throw)`, passed up with `?`; `catch (X $e)` takes it when `$e instanceof X`.
//! - static properties start again with each request (PHP starts every request anew):
//!   [`begin_request`] clears them.
//! - names of classes, functions and methods are found whatever their case.
//!
//! What if: a class or method that is not there (an `Error` thrown, as PHP's "Call to undefined
//! method"); a property not set (null, as PHP 8 reads it with a warning); a method calls itself
//! without end (the thread's stack: `phs` answers 500); an object's property read while the same
//! object is being written (never: each read and write takes the lock for itself alone, and the
//! value to write is worked out before).
//!
//! Written from PHP's documentation, not from PHP's code.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

use super::{f, Array, Key, Value, NULL};

/// What converted code gives back: a value, or an exception on its way up.
pub type R = Result<Value, Throw>;

/// An exception thrown (the object).
#[derive(Clone)]
pub struct Throw(pub Value);

impl Throw {
    /// The class's name.
    pub fn class(&self) -> &str {
        match &self.0 {
            Value::Obj(o) => o.class.name,
            _ => "Exception",
        }
    }

    pub fn message(&self) -> String {
        self.0.prop("message").string()
    }
}

impl fmt::Display for Throw {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Uncaught {}: {}", self.class(), self.message())
    }
}

impl fmt::Debug for Throw {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Throw {}

/// An object: its class and its properties (in the order they were set, as PHP shows them).
pub struct Obj {
    pub class: &'static ClassInfo,
    /// `spl_object_id`: one for each object of a request.
    pub id: u64,
    props: Mutex<Array>,
}

impl Obj {
    fn props(&self) -> std::sync::MutexGuard<'_, Array> {
        // a panic while one was held leaves the props as they were: still readable
        self.props.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self, name: &str) -> Value {
        self.props().get(&Key::of_str(name)).cloned().unwrap_or_default()
    }

    pub fn set(&self, name: &str, v: Value) {
        self.props().set(Key::of_str(name), v);
    }

    pub fn has(&self, name: &str) -> bool {
        self.props().get(&Key::of_str(name)).is_some()
    }

    pub fn unset(&self, name: &str) {
        self.props().remove(&Key::of_str(name));
    }

    /// Its properties as an array (`(array) $o`, `get_object_vars`, `foreach`, JSON).
    pub fn to_array(&self) -> Array {
        self.props().clone()
    }

    /// Its public properties, as code outside the class sees them (`json_encode`): none that
    /// the class or a parent keeps private or protected, none of phs's own (`\0...`).
    pub fn public_array(&self) -> Array {
        let mut hidden: Vec<&str> = Vec::new();
        let mut at = Some(self.class);
        let mut depth = 0;
        while let Some(c) = at {
            hidden.extend_from_slice(c.hidden);
            depth += 1;
            at = if depth > 64 { None } else { c.parent.and_then(class) };
        }
        let mut out = Array::new();
        for (k, x) in self.props().iter() {
            let name = k.to_string();
            if !name.starts_with('\0') && !hidden.contains(&name.as_str()) {
                out.set(k.clone(), x.clone());
            }
        }
        out
    }
}

/// How the object is the object it is, for a method: `$this` and the class `static::` names.
#[derive(Clone)]
pub struct Ctx {
    pub this: Value,
    pub class: &'static str,
}

impl Ctx {
    /// Outside any class (a function).
    pub const NONE: Ctx = Ctx { this: Value::Null, class: "" };
}

/// A method or function as converted.
pub type Method = fn(&Ctx, &mut [Value]) -> R;

/// A method's flags.
pub const STATIC: u8 = 1;
pub const ABSTRACT: u8 = 2;
pub const PRIVATE: u8 = 4;
pub const PROTECTED: u8 = 8;

/// One method of a class: its name in lowercase, its code, its flags, the parameters that are
/// references (`&$x`), and its name as written; for Reflection (reflect.rs), its parameters and
/// attributes as `phs convert` read them (empty for PHP's own classes written here).
pub struct MethodInfo {
    pub lower: &'static str,
    pub name: &'static str,
    pub code: Method,
    pub flags: u8,
    pub by_ref: &'static [usize],
    pub params: &'static [ParamInfo],
    pub attrs: &'static [AttrInfo],
}

/// A parameter: `int $n = 5`.
pub struct ParamInfo {
    pub name: &'static str,
    /// Its type as written, the classes in it by their full names (`?int`, `Phai\Core\Http\Request`,
    /// `int|string`); empty when it has none.
    pub ty: &'static str,
    /// Its value when not given (evaluated each time it is asked for, as PHP).
    pub default: Option<fn() -> R>,
    pub by_ref: bool,
    pub variadic: bool,
    pub attrs: &'static [AttrInfo],
}

/// An attribute: `#[Get('/x/{id}')]`, its class by full name and its arguments (an array: a
/// named argument under its name).
pub struct AttrInfo {
    pub name: &'static str,
    pub args: fn() -> R,
}

/// A class, as `phs convert` writes it (and PHP's own classes here, as this module writes them).
pub struct ClassInfo {
    /// Its full name without the first `\` (`Phai\Core\Db\Db`).
    pub name: &'static str,
    pub parent: Option<&'static str>,
    pub interfaces: &'static [&'static str],
    pub interface: bool,
    pub methods: &'static [MethodInfo],
    /// Its own constants: `None` for one it does not have.
    pub consts: fn(&str) -> Option<R>,
    /// Sets its own properties' first values on a new object.
    pub props: fn(&Value) -> R,
    /// Its own static properties' first values.
    pub statics: fn(&str) -> Option<R>,
    /// Its attributes (`#[Program('ac')]`).
    pub attrs: &'static [AttrInfo],
    /// Its own private and protected properties: left out where only public ones are seen
    /// (`json_encode`).
    pub hidden: &'static [&'static str],
}

fn no_consts(_: &str) -> Option<R> {
    None
}

fn no_props(_: &Value) -> R {
    Ok(NULL)
}

/// The site's classes and functions, given once by the converted site ([`register`]).
struct Table {
    classes: HashMap<String, &'static ClassInfo>,
    functions: HashMap<String, Method>,
    consts: HashMap<&'static str, fn() -> R>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// The converted site's classes, functions (by lowercase name) and global constants. The first
/// call counts; each later one is the same table.
/// A constant of the site: its name and how its value is worked out.
pub type Const = (&'static str, fn() -> R);

/// Classes of PHP's a library beside phs gives (phs-db's PDO), before the site's [`register`].
static LIBS: std::sync::Mutex<Vec<&'static [ClassInfo]>> = std::sync::Mutex::new(Vec::new());

/// A library's classes of PHP's (phs-db's `PDO`...): given before [`register`]; once is enough,
/// a second time of the same is nothing.
pub fn register_lib(classes: &'static [ClassInfo]) {
    let mut l = LIBS.lock().unwrap_or_else(|e| e.into_inner());
    if !l.iter().any(|c| std::ptr::eq(*c, classes)) {
        l.push(classes);
    }
}

pub fn register(classes: &'static [ClassInfo], functions: &'static [(&'static str, Method)], consts: &'static [Const]) {
    // The table is made once. Classes given after it was made (a class looked up first, as a
    // test running beside another does) are found as a late library's are; a site's functions
    // and constants come before anything runs (its ready()).
    if TABLE.get().is_some() {
        late(classes, functions, consts);
        return;
    }
    let mut made = false;
    TABLE.get_or_init(|| {
        made = true;
        let mut t = Table { classes: HashMap::new(), functions: HashMap::new(), consts: HashMap::new() };
        let libs: Vec<&'static [ClassInfo]> = LIBS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for c in BUILTIN.iter().chain(super::datetime::CLASSES).chain(super::reflect::CLASSES).chain(super::include::CLASSES).chain(super::proc::CLASSES).chain(super::net::CLASSES).chain(super::image::CLASSES).chain(super::openssl::CLASSES).chain(super::dom::CLASSES).chain(libs.into_iter().flatten()).chain(classes) {
            t.classes.insert(c.name.to_ascii_lowercase(), c);
        }
        for (n, m) in functions {
            t.functions.insert(n.to_ascii_lowercase(), *m);
        }
        for (n, c) in consts {
            t.consts.insert(n, *c);
        }
        t
    });
    // another thread made the table between the look and the making (a class looked up at the
    // same moment): what was given here is kept as late, not lost
    if made {
        taken(functions, consts);
    } else {
        late(classes, functions, consts);
    }
}

/// The lists of functions and constants already in the table or late, by address: a site's
/// ready() gives the same ones on every request, and only the first time does anything.
static TAKEN: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

/// Whether these lists were taken before; noted as taken now.
fn taken(functions: &'static [(&'static str, Method)], consts: &'static [Const]) -> bool {
    let key = (functions.as_ptr() as usize, consts.as_ptr() as usize);
    let mut t = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    if t.contains(&key) {
        return true;
    }
    t.push(key);
    false
}

/// Functions and constants given after the table was made, found after the table's.
static LATE: std::sync::Mutex<(Vec<(&'static str, Method)>, Vec<Const>)> = std::sync::Mutex::new((Vec::new(), Vec::new()));
static ANY_LATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn late(classes: &'static [ClassInfo], functions: &'static [(&'static str, Method)], consts: &'static [Const]) {
    register_lib(classes);
    if (functions.is_empty() && consts.is_empty()) || taken(functions, consts) {
        return;
    }
    let mut l = LATE.lock().unwrap_or_else(|e| e.into_inner());
    for (n, m) in functions {
        let lower: &'static str = Box::leak(n.to_ascii_lowercase().into_boxed_str());
        if !l.0.iter().any(|(k, _)| *k == lower) {
            l.0.push((lower, *m));
        }
    }
    for c in consts {
        if !l.1.iter().any(|(k, _)| *k == c.0) {
            l.1.push(*c);
        }
    }
    ANY_LATE.store(true, std::sync::atomic::Ordering::Release);
}

/// A site's function by its lower-case name.
fn site_fn(lower: &str) -> Option<Method> {
    if let Some(m) = table().functions.get(lower) {
        return Some(*m);
    }
    if !ANY_LATE.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    LATE.lock().unwrap_or_else(|e| e.into_inner()).0.iter().find(|(k, _)| *k == lower).map(|(_, m)| *m)
}

/// A site's constant.
fn site_const(n: &str) -> Option<fn() -> R> {
    if let Some(c) = table().consts.get(n) {
        return Some(*c);
    }
    if !ANY_LATE.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    LATE.lock().unwrap_or_else(|e| e.into_inner()).1.iter().find(|(k, _)| *k == n).map(|(_, c)| *c)
}

fn table() -> &'static Table {
    TABLE.get_or_init(|| {
        let mut t = Table { classes: HashMap::new(), functions: HashMap::new(), consts: HashMap::new() };
        for c in BUILTIN.iter().chain(super::datetime::CLASSES).chain(super::reflect::CLASSES).chain(super::include::CLASSES).chain(super::proc::CLASSES).chain(super::net::CLASSES).chain(super::image::CLASSES).chain(super::openssl::CLASSES).chain(super::dom::CLASSES) {
            t.classes.insert(c.name.to_ascii_lowercase(), c);
        }
        t
    })
}

/// A class by name, whatever its case, with or without the first `\`.
pub fn class(name: &str) -> Option<&'static ClassInfo> {
    let name = name.trim_start_matches('\\').to_ascii_lowercase();
    table().classes.get(&name).copied().or_else(|| {
        // a library given after the table was made (its ready() called after the site's): its
        // classes looked through, the few there are
        let libs = LIBS.lock().unwrap_or_else(|e| e.into_inner());
        libs.iter().flat_map(|l| l.iter()).find(|c| c.name.eq_ignore_ascii_case(&name))
    })
}

fn class_or_throw(name: &str) -> Result<&'static ClassInfo, Throw> {
    class(name).ok_or_else(|| error("Error", &format!("Class \"{}\" not found", name.trim_start_matches('\\'))))
}

thread_local! {
    static STATICS: RefCell<HashMap<(&'static str, String), Value>> = RefCell::new(HashMap::new());
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    /// `global $x`, `$_SESSION`, a function's `static $x`: by name.
    static CELLS: RefCell<HashMap<&'static str, Value>> = RefCell::new(HashMap::new());
    /// `define('X', v)`.
    static DEFINES: RefCell<HashMap<String, Value>> = RefCell::new(HashMap::new());
    /// What `echo` writes, one buffer for each `ob_start()` (the first: the answer).
    static OUT: RefCell<Vec<Vec<u8>>> = RefCell::new(vec![Vec::new()]);
    /// The boxes made this request ([`bx`]), emptied when the next begins.
    static BOXES: RefCell<(Vec<std::sync::Weak<Obj>>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

/// A new request: static properties, globals and what was echoed start again, as PHP starts
/// every request anew.
/// What a library lets go when a request ends (phs-db: the connections a page opened, as PHP
/// closes them, so no `USE`, `SET` or open transaction of one request reaches the next).
static REQUEST_END: std::sync::Mutex<Vec<fn()>> = std::sync::Mutex::new(Vec::new());

/// `f` runs at the end of every request ([`end_request`]); once however often it is given.
pub fn on_request_end(f: fn()) {
    let mut l = REQUEST_END.lock().unwrap_or_else(|e| e.into_inner());
    if !l.iter().any(|g| std::ptr::fn_addr_eq(*g, f)) {
        l.push(f);
    }
}

/// A request is over: what libraries hold for it let go ([`on_request_end`]).
pub fn end_request() {
    let l: Vec<fn()> = REQUEST_END.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for f in l {
        f();
    }
}

pub fn begin_request() {
    // a box a closure holds that holds the closure (`$walk = function () use (&$walk)`) is a ring
    // nothing else frees: emptied here, as PHP frees what a request made
    let boxes = BOXES.with(|b| std::mem::take(&mut b.borrow_mut().0));
    for w in boxes {
        if let Some(o) = w.upgrade() {
            *o.props() = Array::new();
        }
    }
    BOXES.with(|b| b.borrow_mut().1 = 0);
    STATICS.with(|s| s.borrow_mut().clear());
    CELLS.with(|s| s.borrow_mut().clear());
    DEFINES.with(|s| s.borrow_mut().clear());
    OUT.with(|o| *o.borrow_mut() = vec![Vec::new()]);
    NEXT_ID.with(|n| n.set(1));
    super::include::reset();
    super::proc::reset();
    super::net::reset();
    super::openssl::reset();
    super::dom::reset();
}

// ---- cells: globals, superglobals, a function's static variables ----------------------------
// ---- and boxes: a variable a closure takes by reference (`use (&$x)`) -----------------------

/// Where a cell is: a name (a global, a superglobal, a static variable), or a box ([`bx`]) that
/// a function and its closures share.
pub trait CellKey {
    fn get(&self) -> Value;
    fn put(&self, v: Value);
    /// The value taken out (null left), to be written in place without a copy.
    fn take(&self) -> Value;
}

impl CellKey for &'static str {
    fn get(&self) -> Value {
        CELLS.with(|c| c.borrow().get(*self).cloned().unwrap_or_default())
    }
    fn put(&self, v: Value) {
        CELLS.with(|c| c.borrow_mut().insert(*self, v));
    }
    fn take(&self) -> Value {
        CELLS.with(|c| c.borrow_mut().remove(*self)).unwrap_or_default()
    }
}

impl CellKey for &Value {
    fn get(&self) -> Value {
        match self {
            Value::Obj(o) => o.props().get(&Key::of_str("v")).cloned().unwrap_or_default(),
            _ => NULL,
        }
    }
    fn put(&self, v: Value) {
        if let Value::Obj(o) = self {
            o.props().set(Key::of_str("v"), v);
        }
    }
    fn take(&self) -> Value {
        match self {
            Value::Obj(o) => o.props().remove(&Key::of_str("v")).unwrap_or_default(),
            _ => NULL,
        }
    }
}

/// A box holding `v`: a variable a closure takes by reference, the same one in the function and
/// in each closure that took it (an object is a handle). Emptied when the next request begins.
pub fn bx(v: Value) -> Value {
    let o = new("stdClass", &mut []).unwrap_or_default();
    if let Value::Obj(a) = &o {
        a.props().set(Key::of_str("v"), v);
        BOXES.with(|b| {
            let mut b = b.borrow_mut();
            b.0.push(Arc::downgrade(a));
            // the ones already gone let go of now and then, so a long request's list stays small
            if b.0.len() > 1024 && b.0.len() >= 2 * b.1 {
                b.0.retain(|w| w.strong_count() > 0);
                b.1 = b.0.len();
            }
        });
    }
    o
}

/// The value of a cell (null when not set).
pub fn cell(key: impl CellKey) -> Value {
    key.get()
}

pub fn cell_has(key: &'static str) -> bool {
    CELLS.with(|c| c.borrow().contains_key(key))
}

pub fn cell_set(key: impl CellKey, v: Value) {
    key.put(v);
}

/// `$cell[...] = v`: written in place (taken out while it is written, so it is not copied).
pub fn cell_path(key: impl CellKey, path: &[K], v: Value) -> R {
    let mut cur = key.take();
    let r = set_path(&mut cur, path, v.clone());
    key.put(cur);
    r?;
    Ok(v)
}

/// `unset($cell[...])`.
pub fn cell_unset(key: impl CellKey, path: &[Value]) {
    let mut cur = key.take();
    unset_path(&mut cur, path);
    key.put(cur);
}

// ---- echo and the output buffers ------------------------------------------------------------

/// `echo`, `print`, HTML outside `<?php ?>`.
pub fn echo(v: &Value) {
    OUT.with(|o| {
        if let Some(b) = o.borrow_mut().last_mut() {
            match v {
                // every byte as it is (a picture, a PDF): never turned into text on the way
                Value::Str(_) | Value::Bytes(_) => b.extend_from_slice(&v.bytes()),
                _ => b.extend_from_slice(v.to_string().as_bytes()),
            }
        }
    });
}

/// `ob_start()`.
pub fn ob_start() -> Value {
    OUT.with(|o| o.borrow_mut().push(Vec::new()));
    Value::Bool(true)
}

/// `ob_get_clean()`: what the last buffer holds, the buffer gone (false when there is none).
pub fn ob_get_clean() -> Value {
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        if o.len() > 1 {
            Value::from_bytes(o.pop().unwrap_or_default())
        } else {
            Value::Bool(false)
        }
    })
}

/// `ob_get_contents()`.
pub fn ob_get_contents() -> Value {
    OUT.with(|o| o.borrow().last().map(|b| Value::from_bytes(b.clone())).unwrap_or(Value::Bool(false)))
}

/// `ob_end_clean()`.
pub fn ob_end_clean() -> Value {
    Value::Bool(!ob_get_clean().same(&Value::Bool(false)))
}

/// `ob_get_level()`.
pub fn ob_get_level() -> Value {
    OUT.with(|o| Value::Int(o.borrow().len() as i64 - 1))
}

/// What the request echoed, all of it (the buffers left open included, as PHP sends them).
pub fn take_output() -> String {
    String::from_utf8_lossy(&take_output_bytes()).into_owned()
}

/// [`take_output`] as the bytes they are: the answer's body.
pub fn take_output_bytes() -> Vec<u8> {
    OUT.with(|o| std::mem::replace(&mut *o.borrow_mut(), vec![Vec::new()]).concat())
}

/// What a page does with what may throw: a page catches nothing (PHP's views do not), so an
/// exception there is uncaught, and the answer is 500 with its message, as PHP's.
pub trait Page {
    fn page(self) -> Value;
}

impl Page for R {
    fn page(self) -> Value {
        match self {
            Ok(v) => v,
            Err(t) => panic!("{t}"),
        }
    }
}

// ---- objects -------------------------------------------------------------------------------

/// `new Class(...)`: its properties' first values, from the first parent down, then its
/// constructor.
pub fn new(class_name: &str, args: &mut [Value]) -> R {
    let o = new_bare(class_name)?;
    let Value::Obj(obj) = &o else { return Ok(o) };
    let c = obj.class;
    if let Some((_, m)) = find_method(c, "__construct") {
        (m.code)(&Ctx { this: o.clone(), class: c.name }, args)?;
    }
    Ok(o)
}

/// An object of the class with its properties' first values and no constructor run: what
/// `unserialize` and `ReflectionClass::newInstanceWithoutConstructor` give.
pub fn new_bare(class_name: &str) -> R {
    let c = class_or_throw(class_name)?;
    if c.interface {
        return Err(error("Error", &format!("Cannot instantiate interface {}", c.name)));
    }
    let id = NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    let o = Value::Obj(Arc::new(Obj { class: c, id, props: Mutex::new(Array::new()) }));
    let mut chain = vec![c];
    while let Some(p) = chain.last().and_then(|c| c.parent).and_then(class) {
        chain.push(p);
    }
    for c in chain.iter().rev() {
        (c.props)(&o)?;
    }
    Ok(o)
}

/// A method of a class or of its parents: the class it is written in, and the method.
pub fn find_method(c: &'static ClassInfo, name: &str) -> Option<(&'static ClassInfo, &'static MethodInfo)> {
    let lower = name.to_ascii_lowercase();
    let mut at = Some(c);
    let mut depth = 0;
    while let Some(k) = at {
        if let Some(m) = k.methods.iter().find(|m| m.lower == lower) {
            return Some((k, m));
        }
        depth += 1;
        if depth > 64 {
            break;
        }
        at = k.parent.and_then(class);
    }
    None
}

/// `$obj->name(...)`.
pub fn call(obj: &Value, name: &str, args: &mut [Value]) -> R {
    match obj {
        Value::Obj(o) => match find_method(o.class, name) {
            Some((_, m)) => (m.code)(&Ctx { this: obj.clone(), class: o.class.name }, args),
            None => match find_method(o.class, "__call") {
                Some((_, m)) => {
                    let mut a = [Value::from(name), Value::from(Array::from_values(args.to_vec()))];
                    (m.code)(&Ctx { this: obj.clone(), class: o.class.name }, &mut a)
                }
                None => Err(error("Error", &format!("Call to undefined method {}::{name}()", o.class.name))),
            },
        },
        // a closure's own methods
        Value::Func(_) if name.eq_ignore_ascii_case("__invoke") || name.eq_ignore_ascii_case("call") => invoke(obj, args),
        Value::Null => Err(error("Error", &format!("Call to a member function {name}() on null"))),
        other => Err(error("Error", &format!("Call to a member function {name}() on {}", type_name(other)))),
    }
}

/// `Class::name(...)`, `self::`, `parent::`, `static::`: `ctx` is the caller's, so a method that
/// is not static keeps `$this`; `static::` inside it names the class called.
pub fn scall(ctx: &Ctx, class_name: &str, name: &str, args: &mut [Value]) -> R {
    let c = class_or_throw(class_name)?;
    match find_method(c, name) {
        Some((_, m)) => {
            let this = if m.flags & STATIC != 0 { NULL } else { ctx.this.clone() };
            // `static::` stays the class called through, when it is this class or a child of it
            let called = if !ctx.class.is_empty() && is_a_name(ctx.class, c.name) { ctx.class } else { c.name };
            (m.code)(&Ctx { this, class: called }, args)
        }
        None => match find_method(c, "__callStatic") {
            Some((_, m)) => {
                let mut a = [Value::from(name), Value::from(Array::from_values(args.to_vec()))];
                (m.code)(&Ctx { this: NULL, class: c.name }, &mut a)
            }
            None => Err(error("Error", &format!("Call to undefined method {}::{name}()", c.name))),
        },
    }
}

/// A function of the site, then one of PHP's.
pub fn fcall(name: &str, args: &mut [Value]) -> R {
    let n = name.trim_start_matches('\\');
    let lower = n.to_ascii_lowercase();
    if let Some(m) = site_fn(&lower) {
        return m(&Ctx::NONE, args);
    }
    if let Some(g) = own_function(&lower) {
        return g(args);
    }
    match f::by_name(&n.to_ascii_lowercase()) {
        Some(g) => g.call(args),
        None => Err(error("Error", &format!("Call to undefined function {n}()"))),
    }
}

/// PHP's functions that write into what they are given (`sort($a)`), and those about
/// objects and classes, which `phs::php::f` (values only) does not have.
pub fn own_function(lower: &str) -> Option<fn(&mut [Value]) -> R> {
    Some(match lower {
        "sort" => |a| sort_by_value(a, false, false, None),
        "rsort" => |a| sort_by_value(a, true, false, None),
        "usort" => |a| {
            let f = a.get(1).cloned().unwrap_or_default();
            sort_by_value(a, false, false, Some(f))
        },
        "asort" => |a| sort_by_value(a, false, true, None),
        "arsort" => |a| sort_by_value(a, true, true, None),
        "uasort" => |a| {
            let f = a.get(1).cloned().unwrap_or_default();
            sort_by_value(a, false, true, Some(f))
        },
        "ksort" => |a| sort_by_key(a, false, None),
        "krsort" => |a| sort_by_key(a, true, None),
        "uksort" => |a| {
            let f = a.get(1).cloned().unwrap_or_default();
            sort_by_key(a, false, Some(f))
        },
        "array_push" => |a| {
            let Some((first, rest)) = a.split_first_mut() else { return Ok(Value::Int(0)) };
            let arr = writable(first);
            for v in rest.iter() {
                arr.push(v.clone());
            }
            Ok(Value::Int(arr.len() as i64))
        },
        "array_pop" => |a| {
            let Some(first) = a.first_mut() else { return Ok(NULL) };
            let arr = writable(first);
            let last = arr.keys().last().cloned();
            let out = last.and_then(|k| arr.remove(&k)).unwrap_or_default();
            renumber(first);
            Ok(out)
        },
        "array_shift" => |a| {
            let Some(first) = a.first_mut() else { return Ok(NULL) };
            let arr = writable(first);
            let k = arr.keys().next().cloned();
            let out = k.and_then(|k| arr.remove(&k)).unwrap_or_default();
            renumber(first);
            Ok(out)
        },
        "array_unshift" => |a| {
            let Some((first, rest)) = a.split_first_mut() else { return Ok(Value::Int(0)) };
            let mut out = Array::from_values(rest.iter().cloned());
            if let Value::Array(old) = &*first {
                for (k, v) in old.iter() {
                    match k {
                        Key::Int(_) => out.push(v.clone()),
                        Key::Str(_) => out.set(k.clone(), v.clone()),
                    }
                }
            }
            let n = out.len();
            *first = Value::from(out);
            Ok(Value::Int(n as i64))
        },
        "array_splice" => |a| {
            let off = a.get(1).map(Value::int).unwrap_or(0);
            let len = a.get(2).cloned().unwrap_or_default();
            let with = a.get(3).cloned().unwrap_or_default();
            let Some(first) = a.first_mut() else { return Ok(NULL) };
            let items: Vec<(Key, Value)> = first.as_array().map(|x| x.iter().cloned().collect()).unwrap_or_default();
            let n = items.len() as i64;
            let st = if off < 0 { (n + off).max(0) } else { off.min(n) } as usize;
            let end = if len.is_null() { n as usize } else if len.int() < 0 { ((n + len.int()).max(st as i64)) as usize } else { (st as i64 + len.int()).min(n) as usize };
            let mut kept = Array::new();
            let mut removed = Array::new();
            for (i, (k, v)) in items.iter().enumerate() {
                if i == st {
                    for w in with.to_array().values() {
                        kept.push(w.clone());
                    }
                }
                if i >= st && i < end {
                    removed.push(v.clone());
                } else {
                    match k {
                        Key::Int(_) => kept.push(v.clone()),
                        Key::Str(_) => kept.set(k.clone(), v.clone()),
                    }
                }
            }
            if st >= items.len() {
                for w in with.to_array().values() {
                    kept.push(w.clone());
                }
            }
            *first = Value::from(kept);
            Ok(Value::from(removed))
        },
        "end" => |a| Ok(a.first().and_then(Value::as_array).and_then(|x| x.values().last().cloned()).unwrap_or(Value::Bool(false))),
        "reset" | "current" => |a| Ok(a.first().and_then(Value::as_array).and_then(|x| x.values().next().cloned()).unwrap_or(Value::Bool(false))),
        "key" => |a| Ok(a.first().and_then(Value::as_array).and_then(|x| x.keys().next().cloned()).map(Value::from).unwrap_or_default()),
        // objects and classes
        "get_class" => |a| Ok(class_name(&a.first().cloned().unwrap_or_default())),
        "get_parent_class" => |a| {
            let c = match a.first() {
                Some(Value::Obj(o)) => Some(o.class),
                Some(Value::Str(s)) => class(s),
                _ => None,
            };
            Ok(c.and_then(|c| c.parent).map(Value::from).unwrap_or(Value::Bool(false)))
        },
        "get_object_vars" => |a| Ok(to_array(&a.first().cloned().unwrap_or_default())),
        "is_object" => |a| Ok(Value::Bool(matches!(a.first(), Some(Value::Obj(_) | Value::Func(_))) && !a.first().is_some_and(super::proc::is_res_obj))),
        "is_a" | "is_subclass_of" => |a| {
            let want = a.get(1).map(Value::string).unwrap_or_default();
            let c = match a.first() {
                Some(Value::Obj(o)) => Some(o.class),
                Some(Value::Str(s)) => class(s),
                _ => None,
            };
            Ok(Value::Bool(c.is_some_and(|c| is_a(c, &want))))
        },
        "class_exists" | "interface_exists" | "enum_exists" => |a| Ok(Value::Bool(a.first().is_some_and(|n| class(&n.string()).is_some()))),
        "function_exists" => |a| {
            let n = a.first().map(Value::string).unwrap_or_default().trim_start_matches('\\').to_ascii_lowercase();
            Ok(Value::Bool(site_fn(&n).is_some() || f::by_name(&n).is_some() || own_function(&n).is_some()))
        },
        "method_exists" => |a| {
            let m = a.get(1).map(Value::string).unwrap_or_default();
            let c = match a.first() {
                Some(Value::Obj(o)) => Some(o.class),
                Some(Value::Str(s)) => class(s),
                _ => None,
            };
            Ok(Value::Bool(c.is_some_and(|c| find_method(c, &m).is_some())))
        },
        "property_exists" => |a| {
            let p = a.get(1).map(Value::string).unwrap_or_default();
            Ok(Value::Bool(match a.first() {
                Some(Value::Obj(o)) => o.has(&p),
                _ => false,
            }))
        },
        "spl_object_id" => |a| Ok(match a.first() {
            Some(Value::Obj(o)) => Value::Int(o.id as i64),
            _ => Value::Int(0),
        }),
        "spl_object_hash" => |a| Ok(match a.first() {
            Some(Value::Obj(o)) => Value::from(format!("{:032x}", o.id)),
            _ => Value::from(""),
        }),
        "call_user_func" => |a| {
            let Some((f, rest)) = a.split_first_mut() else { return Ok(NULL) };
            invoke(f, rest)
        },
        "call_user_func_array" => |a| {
            let f = a.first().cloned().unwrap_or_default();
            let mut args: Vec<Value> = a.get(1).cloned().unwrap_or_default().values().collect();
            invoke(&f, &mut args)
        },
        "is_callable" => |a| Ok(Value::Bool(match a.first() {
            Some(Value::Func(_)) => true,
            Some(Value::Str(s)) => {
                let n = s.trim_start_matches('\\').to_ascii_lowercase();
                site_fn(&n).is_some() || f::by_name(&n).is_some() || own_function(&n).is_some()
            }
            Some(Value::Array(x)) if x.len() == 2 => {
                let m = x.get(&Key::Int(1)).map(Value::string).unwrap_or_default();
                match x.get(&Key::Int(0)) {
                    Some(Value::Obj(o)) => find_method(o.class, &m).is_some(),
                    Some(Value::Str(c)) => class(c).is_some_and(|c| find_method(c, &m).is_some()),
                    _ => false,
                }
            }
            Some(Value::Obj(o)) => find_method(o.class, "__invoke").is_some(),
            _ => false,
        })),
        "iterator_to_array" => |a| {
            let x = a.first().cloned().unwrap_or_default();
            let keep = a.get(1).is_none_or(Value::truthy);
            let mut out = Array::new();
            for (k, v) in each(&x)? {
                if keep {
                    out.set(Key::of(&k), v);
                } else {
                    out.push(v);
                }
            }
            Ok(Value::from(out))
        },
        "proc_open" => super::proc::proc_open,
        "curl_init" => super::net::curl_init,
        "curl_setopt" => super::net::curl_setopt,
        "curl_setopt_array" => super::net::curl_setopt_array,
        "curl_exec" => super::net::curl_exec,
        "curl_getinfo" => super::net::curl_getinfo,
        "curl_error" => super::net::curl_error,
        "curl_errno" => super::net::curl_errno,
        "curl_close" => super::net::curl_close,
        "curl_reset" => super::net::curl_reset,
        "curl_version" => super::net::curl_version,
        "stream_socket_client" => super::net::stream_socket_client,
        "stream_socket_enable_crypto" => super::net::stream_socket_enable_crypto,
        "stream_set_timeout" => super::net::stream_set_timeout,
        "mb_ereg" => super::mbregex::mb_ereg,
        "mb_eregi" => super::mbregex::mb_eregi,
        "stream_context_create" => super::net::stream_context_create,
        "stream_context_get_options" => super::net::stream_context_get_options,
        "http_get_last_response_headers" => super::net::http_get_last_response_headers,
        "http_clear_last_response_headers" => super::net::http_clear_last_response_headers,
        "opcache_invalidate" => super::net::opcache_invalidate,
        "openssl_pkcs12_read" => super::openssl::openssl_pkcs12_read,
        "openssl_pkey_get_private" => super::openssl::openssl_pkey_get_private,
        "openssl_sign" => super::openssl::openssl_sign,
        "openssl_verify" => super::openssl::openssl_verify,
        "openssl_error_string" => super::openssl::openssl_error_string,
        "openssl_x509_parse" => super::openssl::openssl_x509_parse,
        "preg_match" => super::preg::preg_match,
        "preg_match_all" => super::preg::preg_match_all,
        "preg_replace" => super::preg::preg_replace,
        "preg_replace_callback" => super::preg::preg_replace_callback,
        "preg_split" => super::preg::preg_split,
        "preg_quote" => super::preg::preg_quote,
        "preg_grep" => super::preg::preg_grep,
        "preg_last_error" => super::preg::preg_last_error,
        "preg_last_error_msg" => super::preg::preg_last_error_msg,
        "parse_str" => |a| {
            let r = super::text::parse_query(&a.first().map(|v| v.bytes().into_owned()).unwrap_or_default());
            if let Some(out) = a.get_mut(1) {
                *out = Value::from(r);
            }
            Ok(Value::Null)
        },
        "array_walk" => |a| {
            let cb = a.get(1).cloned().unwrap_or_default();
            let extra = a.get(2).cloned();
            let Some(Value::Array(items)) = a.first().cloned() else { return Ok(Value::Bool(false)) };
            let mut out = (*items).clone();
            for (k, v) in items.iter() {
                let mut args = vec![v.clone(), Value::from(k.clone())];
                if let Some(e) = &extra {
                    args.push(e.clone());
                }
                invoke(&cb, &mut args)?;
                out.set(k.clone(), args.swap_remove(0));
            }
            a[0] = Value::from(out);
            Ok(Value::Bool(true))
        },
        "define" => |a| Ok(define(&a.first().cloned().unwrap_or_default(), &a.get(1).cloned().unwrap_or_default())),
        "defined" => |a| Ok(defined(&a.first().cloned().unwrap_or_default())),
        "ob_start" => |_| Ok(ob_start()),
        "ob_get_clean" => |_| Ok(ob_get_clean()),
        "ob_get_contents" => |_| Ok(ob_get_contents()),
        "ob_end_clean" => |_| Ok(ob_end_clean()),
        "ob_get_level" => |_| Ok(ob_get_level()),
        _ => return None,
    })
}

/// The first argument as an array to write into (made one when it is not).
fn writable(v: &mut Value) -> &mut Array {
    if !matches!(v, Value::Array(_)) {
        *v = Value::from(Array::new());
    }
    match v {
        Value::Array(a) => Arc::make_mut(a),
        _ => unreachable!("made an array above"),
    }
}

/// Integer keys 0, 1, 2... again (array_pop, array_shift), string keys kept.
fn renumber(v: &mut Value) {
    let Value::Array(a) = &*v else { return };
    let mut out = Array::new();
    for (k, x) in a.iter() {
        match k {
            Key::Int(_) => out.push(x.clone()),
            Key::Str(_) => out.set(k.clone(), x.clone()),
        }
    }
    *v = Value::from(out);
}

/// A comparison PHP's way: the callback's answer, or `<=>`.
fn compare(f: &Option<Value>, a: &Value, b: &Value) -> Result<std::cmp::Ordering, Throw> {
    Ok(match f {
        Some(f) => invoke(f, &mut [a.clone(), b.clone()])?.int().cmp(&0),
        None => a.cmp_loose(b).unwrap_or(std::cmp::Ordering::Equal),
    })
}

/// sort, rsort, usort (keys made 0, 1, 2...), asort, arsort, uasort (keys kept); stable, as
/// PHP 8's; the first exception the callback throws ends it.
fn sort_by_value(a: &mut [Value], reverse: bool, keep: bool, f: Option<Value>) -> R {
    let Some(first) = a.first_mut() else { return Ok(Value::Bool(false)) };
    let mut items: Vec<(Key, Value)> = first.as_array().map(|x| x.iter().cloned().collect()).unwrap_or_default();
    let mut err = None;
    items.sort_by(|x, y| match compare(&f, &x.1, &y.1) {
        Ok(o) => if reverse { o.reverse() } else { o },
        Err(t) => {
            err.get_or_insert(t);
            std::cmp::Ordering::Equal
        }
    });
    if let Some(t) = err {
        return Err(t);
    }
    let mut out = Array::new();
    for (k, v) in items {
        if keep {
            out.set(k, v);
        } else {
            out.push(v);
        }
    }
    *first = Value::from(out);
    Ok(Value::Bool(true))
}

fn sort_by_key(a: &mut [Value], reverse: bool, f: Option<Value>) -> R {
    let Some(first) = a.first_mut() else { return Ok(Value::Bool(false)) };
    let mut items: Vec<(Key, Value)> = first.as_array().map(|x| x.iter().cloned().collect()).unwrap_or_default();
    let mut err = None;
    items.sort_by(|x, y| match compare(&f, &Value::from(x.0.clone()), &Value::from(y.0.clone())) {
        Ok(o) => if reverse { o.reverse() } else { o },
        Err(t) => {
            err.get_or_insert(t);
            std::cmp::Ordering::Equal
        }
    });
    if let Some(t) = err {
        return Err(t);
    }
    let mut out = Array::new();
    for (k, v) in items {
        out.set(k, v);
    }
    *first = Value::from(out);
    Ok(Value::Bool(true))
}

/// Calls something PHP calls a callable: a closure, a function's name, `"Class::method"`,
/// `[$obj, 'method']` or `['Class', 'method']`.
pub fn invoke(callable: &Value, args: &mut [Value]) -> R {
    match callable {
        Value::Func(func) => func(args),
        Value::Str(s) => match s.split_once("::") {
            Some((c, m)) => scall(&Ctx::NONE, c, m, args),
            None => fcall(s, args),
        },
        Value::Array(a) if a.len() == 2 => {
            let (target, m) = (a.get(&Key::Int(0)).cloned().unwrap_or_default(), a.get(&Key::Int(1)).cloned().unwrap_or_default().string());
            match target {
                Value::Obj(_) => call(&target, &m, args),
                Value::Str(c) => scall(&Ctx::NONE, &c, &m, args),
                _ => Err(error("Error", "Array callback must have exactly two elements")),
            }
        }
        Value::Obj(_) => call(callable, "__invoke", args),
        _ => Err(error("Error", "Value not callable")),
    }
}

/// `$a[k]`: an array's item, a string's character, an object's `offsetGet` (ArrayAccess);
/// null when it is not there.
pub fn idx(base: &Value, k: &Value) -> R {
    match base {
        Value::Obj(_) => call(base, "offsetGet", &mut [k.clone()]),
        _ => Ok(base.at(k.clone())),
    }
}

/// `foreach ($x as $k => $v)`: an array's pairs, an object's: its getIterator()'s
/// (IteratorAggregate) or its properties.
pub fn each(x: &Value) -> Result<Vec<(Value, Value)>, Throw> {
    match x {
        Value::Obj(o) => {
            if find_method(o.class, "getIterator").is_some() {
                let it = call(x, "getIterator", &mut [])?;
                return each(&it);
            }
            Ok(o.to_array().iter().map(|(k, v)| (Value::from(k.clone()), v.clone())).collect())
        }
        _ => Ok(x.iter().collect()),
    }
}

/// `clone $o`: a new object of its class with its properties (the handles in them shared, as
/// PHP's shallow copy), then its `__clone`.
pub fn clone(v: &Value) -> R {
    let Value::Obj(o) = v else {
        return Err(error("Error", "__clone method called on non-object"));
    };
    let id = NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    let copy = Value::Obj(Arc::new(Obj { class: o.class, id, props: Mutex::new(o.to_array()) }));
    if find_method(o.class, "__clone").is_some() {
        call(&copy, "__clone", &mut [])?;
    }
    Ok(copy)
}

/// `(array) $x`: an object's properties; otherwise as [`Value::to_array`].
pub fn to_array(v: &Value) -> Value {
    match v {
        Value::Obj(o) => Value::from(o.to_array()),
        _ => v.to_array(),
    }
}

/// `(object) $x`: a stdClass with an array's items as its properties.
pub fn to_object(v: &Value) -> R {
    if let Value::Obj(_) = v {
        return Ok(v.clone());
    }
    let o = new("stdClass", &mut [])?;
    if let Value::Obj(obj) = &o {
        match v {
            Value::Array(a) => {
                for (k, x) in a.iter() {
                    obj.set(&k.to_string(), x.clone());
                }
            }
            Value::Null => {}
            other => obj.set("scalar", other.clone()),
        }
    }
    Ok(o)
}

/// `exit` / `die`: what was given is echoed (a string) and the request ends, through every
/// `catch (Throwable)` (an exit is not one).
pub fn exit(v: &Value) -> R {
    match v {
        // `exit(3)`: the command line's status (a web answer has none)
        Value::Int(n) => EXIT_STATUS.with(|s| s.set(*n as i32)),
        Value::Null | Value::Bool(_) | Value::Float(_) => {}
        _ => echo(v),
    }
    Err(Throw(new("Phs\\Exit", &mut [])?))
}

thread_local! {
    static EXIT_STATUS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// The status `exit(n)` gave in this run (0 when none), taken.
pub fn take_exit_status() -> i32 {
    EXIT_STATUS.with(|s| s.replace(0))
}

/// Whether what came up is an `exit`, not an exception.
pub fn is_exit(t: &Throw) -> bool {
    matches!(&t.0, Value::Obj(o) if o.class.name == "Phs\\Exit")
}

/// `$obj->name` (null when not set).
pub fn prop(obj: &Value, name: &str) -> Value {
    match obj {
        Value::Obj(_) => obj.prop(name),
        _ => NULL,
    }
}

/// `unset($obj->name)`.
pub fn unset_prop(obj: &Value, name: &str) {
    if let Value::Obj(o) = obj {
        o.unset(name);
    }
}

/// A class named by a value: an object's class, or the name a string holds.
pub fn class_name_of(v: &Value) -> String {
    match v {
        Value::Obj(o) => o.class.name.to_string(),
        other => other.string(),
    }
}

/// `$obj->name = v`.
pub fn set_prop(obj: &Value, name: &str, v: Value) -> R {
    match obj {
        Value::Obj(o) => {
            if !(o.class.name.starts_with("DOM") && super::dom::set(o, name, &v)) {
                o.set(name, v.clone());
            }
            Ok(v)
        }
        _ => Err(error("Error", &format!("Attempt to assign property \"{name}\" on {}", type_name(obj)))),
    }
}

/// `$obj->name[...] = v` and the like: the property read, written into, set again.
pub fn set_prop_path(obj: &Value, name: &str, path: &[K], v: Value) -> R {
    let Value::Obj(o) = obj else {
        return Err(error("Error", &format!("Attempt to modify property \"{name}\" on {}", type_name(obj))));
    };
    // taken out while it is written (the object's lock held for the move alone): one copy, not two
    let mut cur = {
        let mut p = o.props();
        match p.get_mut(&Key::of_str(name)) {
            Some(slot) => std::mem::take(slot),
            None => NULL,
        }
    };
    set_path(&mut cur, path, v.clone())?;
    o.set(name, cur);
    Ok(v)
}

// ---- static properties and constants -------------------------------------------------------

/// The class a static property is declared in, and its first value.
fn static_home(class_name: &str, prop: &str) -> Result<(&'static str, R), Throw> {
    let c = class_or_throw(class_name)?;
    let mut at = Some(c);
    while let Some(k) = at {
        if let Some(first) = (k.statics)(prop) {
            return Ok((k.name, first));
        }
        at = k.parent.and_then(class);
    }
    Err(error("Error", &format!("Access to undeclared static property {}::${prop}", c.name)))
}

/// `Class::$prop`.
pub fn sget(class_name: &str, prop: &str) -> R {
    let (home, first) = static_home(class_name, prop)?;
    let key = (home, prop.to_string());
    if let Some(v) = STATICS.with(|s| s.borrow().get(&key).cloned()) {
        return Ok(v);
    }
    let v = first?;
    STATICS.with(|s| s.borrow_mut().insert(key, v.clone()));
    Ok(v)
}

/// `Class::$prop = v`.
pub fn sset(class_name: &str, prop: &str, v: Value) -> R {
    let (home, _) = static_home(class_name, prop)?;
    STATICS.with(|s| s.borrow_mut().insert((home, prop.to_string()), v.clone()));
    Ok(v)
}

/// `Class::$prop[...] = v`.
pub fn sset_path(class_name: &str, prop: &str, path: &[K], v: Value) -> R {
    let (home, _) = static_home(class_name, prop)?;
    let mut cur = sget(class_name, prop)?;
    // the map's own copy let go first, so the array is not copied to be written
    STATICS.with(|s| s.borrow_mut().remove(&(home, prop.to_string())));
    let r = set_path(&mut cur, path, v.clone());
    STATICS.with(|s| s.borrow_mut().insert((home, prop.to_string()), cur));
    r?;
    Ok(v)
}

/// `Class::NAME`, from the class up its parents and interfaces.
pub fn cconst(class_name: &str, name: &str) -> R {
    if name.eq_ignore_ascii_case("class") {
        return Ok(Value::from(class(class_name).map_or(class_name.trim_start_matches('\\'), |c| c.name)));
    }
    let c = class_or_throw(class_name)?;
    let mut todo = vec![c];
    let mut seen = 0;
    while let Some(k) = todo.pop() {
        if let Some(v) = (k.consts)(name) {
            return v;
        }
        seen += 1;
        if seen > 256 {
            break;
        }
        todo.extend(k.interfaces.iter().filter_map(|i| class(i)));
        if let Some(p) = k.parent.and_then(class) {
            todo.push(p);
        }
    }
    Err(error("Error", &format!("Undefined constant {}::{name}", c.name)))
}

/// `define('X', v)`: false when X is there already, as PHP's.
pub fn define(name: &Value, v: &Value) -> Value {
    let n = name.string().trim_start_matches('\\').to_string();
    if site_const(n.as_str()).is_some() || DEFINES.with(|d| d.borrow().contains_key(&n)) {
        return Value::Bool(false);
    }
    DEFINES.with(|d| d.borrow_mut().insert(n, v.clone()));
    Value::Bool(true)
}

/// `defined('X')`.
pub fn defined(name: &Value) -> Value {
    let n = name.string();
    let n = n.trim_start_matches('\\');
    Value::Bool(site_const(n).is_some() || DEFINES.with(|d| d.borrow().contains_key(n)) || php_const(n).is_some())
}

static ROOT: OnceLock<String> = OnceLock::new();

/// Where the site's files are (`__DIR__`'s first part): given once when the site starts; `.`
/// until then.
pub fn set_root(root: &str) {
    let _ = ROOT.set(root.trim_end_matches('/').to_string());
}

/// `__DIR__`, `__FILE__`: a path of the PHP site, under the site's folder.
pub fn site_path(rel: &str) -> Value {
    let root = ROOT.get().map_or(".", String::as_str);
    Value::from(if rel.is_empty() { root.to_string() } else { format!("{root}/{rel}") })
}

/// A global constant: the site's (`define`, `const`), then PHP's.
pub fn gconst(name: &str) -> R {
    let n = name.trim_start_matches('\\');
    if let Some(v) = DEFINES.with(|d| d.borrow().get(n).cloned()) {
        return Ok(v);
    }
    if let Some(c) = site_const(n) {
        return c();
    }
    php_const(n).ok_or_else(|| error("Error", &format!("Undefined constant \"{n}\"")))
}

/// PHP's own constants that converted code uses.
fn php_const(n: &str) -> Option<Value> {
    Some(match n {
        "PHP_EOL" => Value::from("\n"),
        "PHP_INT_MAX" => Value::Int(i64::MAX),
        "PHP_INT_MIN" => Value::Int(i64::MIN),
        "PHP_INT_SIZE" => Value::Int(8),
        "PHP_FLOAT_EPSILON" => Value::Float(f64::EPSILON),
        "PHP_FLOAT_MAX" => Value::Float(f64::MAX),
        "PHP_VERSION" => Value::from("8.2.0"),
        "PHP_OS" | "PHP_OS_FAMILY" => Value::from("Linux"),
        "DIRECTORY_SEPARATOR" => Value::from("/"),
        // parse_url's parts (text.rs: the same order)
        "PHP_URL_SCHEME" => Value::Int(0),
        "PHP_URL_HOST" => Value::Int(1),
        "PHP_URL_PORT" => Value::Int(2),
        "PHP_URL_USER" => Value::Int(3),
        "PHP_URL_PASS" => Value::Int(4),
        "PHP_URL_PATH" => Value::Int(5),
        "PHP_URL_QUERY" => Value::Int(6),
        "PHP_URL_FRAGMENT" => Value::Int(7),
        "ENT_XML1" => Value::Int(16),
        "FILEINFO_MIME_TYPE" => Value::Int(16),
        "ZLIB_ENCODING_RAW" => Value::Int(-15),
        "ZLIB_ENCODING_DEFLATE" => Value::Int(15),
        "ZLIB_ENCODING_GZIP" => Value::Int(31),
        "ZLIB_NO_FLUSH" => Value::Int(0),
        "ZLIB_PARTIAL_FLUSH" => Value::Int(1),
        "ZLIB_SYNC_FLUSH" => Value::Int(2),
        "ZLIB_FULL_FLUSH" => Value::Int(3),
        "ZLIB_BLOCK" => Value::Int(5),
        "ZLIB_FINISH" => Value::Int(4),
        "OPENSSL_ALGO_SHA1" => Value::Int(1),
        "OPENSSL_ALGO_SHA224" => Value::Int(6),
        "OPENSSL_ALGO_SHA256" => Value::Int(7),
        "OPENSSL_ALGO_SHA384" => Value::Int(8),
        "OPENSSL_ALGO_SHA512" => Value::Int(9),
        "OPENSSL_KEYTYPE_RSA" => Value::Int(0),
        "PATHINFO_DIRNAME" => Value::Int(1),
        "PATHINFO_BASENAME" => Value::Int(2),
        "PATHINFO_EXTENSION" => Value::Int(4),
        "PATHINFO_FILENAME" => Value::Int(8),
        "FILEINFO_NONE" => Value::Int(0),
        "FILEINFO_MIME" => Value::Int(1040),
        "FILEINFO_MIME_ENCODING" => Value::Int(1024),
        "IMAGETYPE_GIF" => Value::Int(super::image::IMAGETYPE_GIF),
        "IMAGETYPE_JPEG" => Value::Int(super::image::IMAGETYPE_JPEG),
        "IMAGETYPE_PNG" => Value::Int(super::image::IMAGETYPE_PNG),
        "IMAGETYPE_BMP" => Value::Int(super::image::IMAGETYPE_BMP),
        "IMAGETYPE_WEBP" => Value::Int(super::image::IMAGETYPE_WEBP),
        // no PHP program here: a site that runs `php` finds none
        "PHP_BINARY" => Value::from(""),
        "PHP_SAPI" => Value::from(super::sapi::sapi_name()),
        "STDIN" => super::proc::std_stream(0),
        "STDOUT" => super::proc::std_stream(1),
        "STDERR" => super::proc::std_stream(2),
        "EXTR_OVERWRITE" => Value::Int(0),
        "EXTR_SKIP" => Value::Int(1),
        "EXTR_PREFIX_SAME" => Value::Int(2),
        "EXTR_PREFIX_ALL" => Value::Int(3),
        "EXTR_PREFIX_INVALID" => Value::Int(4),
        "EXTR_IF_EXISTS" => Value::Int(6),
        "EXTR_PREFIX_IF_EXISTS" => Value::Int(5),
        "EXTR_REFS" => Value::Int(256),
        "M_PI" => Value::Float(std::f64::consts::PI),
        "NAN" => Value::Float(f64::NAN),
        "INF" => Value::Float(f64::INFINITY),
        "E_ALL" => Value::Int(32767),
        "E_ERROR" => Value::Int(1),
        "E_WARNING" => Value::Int(2),
        "E_NOTICE" => Value::Int(8),
        "E_DEPRECATED" => Value::Int(8192),
        "E_STRICT" => Value::Int(2048),
        "ENT_QUOTES" => Value::Int(3),
        "ENT_COMPAT" => Value::Int(2),
        "ENT_NOQUOTES" => Value::Int(0),
        "ENT_HTML401" => Value::Int(0),
        "ENT_HTML5" => Value::Int(48),
        "ENT_SUBSTITUTE" => Value::Int(8),
        "JSON_PRETTY_PRINT" => Value::Int(128),
        "JSON_UNESCAPED_SLASHES" => Value::Int(64),
        "JSON_UNESCAPED_UNICODE" => Value::Int(256),
        "JSON_THROW_ON_ERROR" => Value::Int(4_194_304),
        "JSON_PRESERVE_ZERO_FRACTION" => Value::Int(1024),
        "JSON_HEX_TAG" => Value::Int(1),
        "JSON_HEX_AMP" => Value::Int(2),
        "JSON_HEX_APOS" => Value::Int(4),
        "JSON_HEX_QUOT" => Value::Int(8),
        "JSON_NUMERIC_CHECK" => Value::Int(32),
        "JSON_INVALID_UTF8_SUBSTITUTE" => Value::Int(2_097_152),
        "JSON_BIGINT_AS_STRING" => Value::Int(2),
        "JSON_OBJECT_AS_ARRAY" => Value::Int(1),
        "ARRAY_FILTER_USE_KEY" => Value::Int(2),
        "ARRAY_FILTER_USE_BOTH" => Value::Int(1),
        "SORT_REGULAR" => Value::Int(0),
        "SORT_NUMERIC" => Value::Int(1),
        "SORT_STRING" => Value::Int(2),
        "SORT_NATURAL" => Value::Int(6),
        "SORT_FLAG_CASE" => Value::Int(8),
        "COUNT_RECURSIVE" => Value::Int(1),
        "PREG_SET_ORDER" => Value::Int(2),
        "PREG_PATTERN_ORDER" => Value::Int(1),
        "PREG_OFFSET_CAPTURE" => Value::Int(256),
        "PREG_SPLIT_NO_EMPTY" => Value::Int(1),
        "PREG_SPLIT_DELIM_CAPTURE" => Value::Int(2),
        "PREG_UNMATCHED_AS_NULL" => Value::Int(512),
        "STR_PAD_RIGHT" => Value::Int(1),
        "STR_PAD_LEFT" => Value::Int(0),
        "STR_PAD_BOTH" => Value::Int(2),
        "LOCK_EX" => Value::Int(2),
        "LOCK_SH" => Value::Int(1),
        "LOCK_UN" => Value::Int(3),
        "LOCK_NB" => Value::Int(4),
        "SEEK_SET" => Value::Int(0),
        "SEEK_CUR" => Value::Int(1),
        "SEEK_END" => Value::Int(2),
        "FILE_APPEND" => Value::Int(8),
        "FILTER_VALIDATE_EMAIL" => Value::Int(274),
        "FILTER_VALIDATE_INT" => Value::Int(257),
        "FILTER_VALIDATE_FLOAT" => Value::Int(259),
        "FILTER_VALIDATE_BOOLEAN" | "FILTER_VALIDATE_BOOL" => Value::Int(258),
        "FILTER_VALIDATE_URL" => Value::Int(273),
        "FILTER_VALIDATE_IP" => Value::Int(275),
        "FILTER_NULL_ON_FAILURE" => Value::Int(134_217_728),
        "PHP_SESSION_ACTIVE" => Value::Int(2),
        "PHP_SESSION_NONE" => Value::Int(1),
        "PASSWORD_DEFAULT" | "PASSWORD_BCRYPT" => Value::from("2y"),
        "MB_CASE_TITLE" => Value::Int(2),
        "MB_CASE_UPPER" => Value::Int(0),
        "MB_CASE_LOWER" => Value::Int(1),
        n if n.starts_with("CURL") || n.starts_with("STREAM_") => return super::net::constant(n),
        _ => return None,
    })
}

// ---- writing into a value ------------------------------------------------------------------

/// One step of a place written into: `[k]`, or `[]` (the next index).
pub enum K {
    Key(Value),
    Push,
}

/// `$a[k1][k2][] = v`: each step made an array when it is null (as PHP makes one), the arrays on
/// the way copied only when shared.
pub fn set_path(base: &mut Value, path: &[K], v: Value) -> Result<(), Throw> {
    let Some((first, rest)) = path.split_first() else {
        *base = v;
        return Ok(());
    };
    match base {
        Value::Null => *base = Value::from(Array::new()),
        Value::Bool(false) => *base = Value::from(Array::new()),
        Value::Str(s) if s.is_empty() => *base = Value::from(Array::new()),
        // an object that is written through `[...]` (ArrayAccess): its offsetSet / offsetGet
        Value::Obj(_) => {
            let obj = base.clone();
            return match (first, rest.is_empty()) {
                (K::Key(k), true) => call(&obj, "offsetSet", &mut [k.clone(), v]).map(|_| ()),
                (K::Push, true) => call(&obj, "offsetSet", &mut [NULL, v]).map(|_| ()),
                (K::Key(k), false) => {
                    let mut inner = call(&obj, "offsetGet", &mut [k.clone()])?;
                    set_path(&mut inner, rest, v)?;
                    call(&obj, "offsetSet", &mut [k.clone(), inner]).map(|_| ())
                }
                (K::Push, false) => Err(error("Error", "Cannot use [] for reading")),
            };
        }
        _ => {}
    }
    match base {
        Value::Array(a) => {
            let a = Arc::make_mut(a);
            let slot = match first {
                K::Key(k) => a.slot(Key::of(k)),
                K::Push => a.push_slot(),
            };
            set_path(slot, rest, v)
        }
        Value::Str(_) | Value::Bytes(_) => set_offset(base, first, rest.is_empty(), v),
        other => Err(error("Error", &format!("Cannot use a scalar value as an array ({})", type_name(other)))),
    }
}

/// `$s[i] = v` on a string, as PHP 8: one byte put at `i` (from the end when negative), the string
/// padded with spaces when `i` is past its end, the first byte of `v` only. A UUID's version bits
/// (`$b[6] = chr(...)` over random_bytes) are written so.
fn set_offset(base: &mut Value, k: &K, last: bool, v: Value) -> Result<(), Throw> {
    let K::Key(k) = k else {
        return Err(error("Error", "[] operator not supported for strings"));
    };
    if !last {
        return Err(error("Error", "Cannot use string offset as an array"));
    }
    let i = match k {
        Value::Int(i) => *i,
        Value::Bool(b) => *b as i64,
        Value::Float(f) => *f as i64,
        Value::Null => 0,
        other => match other.string().trim().parse::<i64>() {
            Ok(i) if other.string().trim() == other.string() => i,
            _ => return Err(error("TypeError", &format!("Cannot access offset of type {} on string", type_name(other)))),
        },
    };
    let put = v.bytes();
    let Some(&byte) = put.first() else {
        return Err(error("Error", "Cannot assign an empty string to a string offset"));
    };
    if put.len() > 1 {
        eprintln!("PHP Warning: Only the first byte will be assigned to the string offset");
    }
    let mut b = base.bytes().into_owned();
    let at = if i < 0 { b.len() as i64 + i } else { i };
    if at < 0 {
        eprintln!("PHP Warning: Illegal string offset {i}");
        return Ok(());
    }
    let at = at as usize;
    if at >= b.len() {
        b.resize(at, b' ');
        b.push(byte);
    } else {
        b[at] = byte;
    }
    *base = match String::from_utf8(b) {
        Ok(t) => Value::from(t),
        Err(e) => Value::Bytes(Arc::new(super::Bin::Raw(e.into_bytes()))),
    };
    Ok(())
}

/// `unset($a[k1][k2])`.
pub fn unset_path(base: &mut Value, path: &[Value]) {
    let Some((first, rest)) = path.split_first() else { return };
    match base {
        Value::Array(a) => {
            let a = Arc::make_mut(a);
            if rest.is_empty() {
                a.remove(&Key::of(first));
            } else if let Some(slot) = a.get_mut(&Key::of(first)) {
                unset_path(slot, rest);
            }
        }
        Value::Obj(_) if rest.is_empty() => {
            let _ = call(base, "offsetUnset", &mut [first.clone()]);
        }
        _ => {}
    }
}

// ---- classes -------------------------------------------------------------------------------

/// Whether the class named `child` is `parent` or under it (by names, case ignored).
fn is_a_name(child: &str, parent: &str) -> bool {
    class(child).is_some_and(|c| is_a(c, parent))
}

/// Whether a class is `name`, a child of it, or has it as an interface.
pub fn is_a(c: &'static ClassInfo, name: &str) -> bool {
    let want = name.trim_start_matches('\\');
    let mut todo = vec![c];
    let mut seen = 0;
    while let Some(k) = todo.pop() {
        if k.name.eq_ignore_ascii_case(want) {
            return true;
        }
        seen += 1;
        if seen > 256 {
            return false;
        }
        todo.extend(k.interfaces.iter().filter_map(|i| class(i)));
        if let Some(p) = k.parent.and_then(class) {
            todo.push(p);
        }
    }
    false
}

/// `$v instanceof Class`.
pub fn instance_of(v: &Value, name: &str) -> bool {
    match v {
        Value::Obj(o) => is_a(o.class, name),
        Value::Func(_) => name.trim_start_matches('\\').eq_ignore_ascii_case("Closure"),
        _ => false,
    }
}

/// `get_class($o)`, `$o::class`.
pub fn class_name(v: &Value) -> Value {
    match v {
        Value::Obj(o) => Value::from(o.class.name),
        Value::Func(_) => Value::from("Closure"),
        _ => Value::Bool(false),
    }
}

/// PHP's name of a value's type in its messages.
pub fn type_name(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(_) => "bool".into(),
        Value::Int(_) => "int".into(),
        Value::Float(_) => "float".into(),
        Value::Str(_) | Value::Bytes(_) => "string".into(),
        Value::Array(_) => "array".into(),
        Value::Func(_) => "Closure".into(),
        Value::Obj(o) => o.class.name.into(),
    }
}

// ---- PHP's own classes ---------------------------------------------------------------------

/// An exception of one of PHP's classes, with its message.
pub fn error(class_name: &str, message: &str) -> Throw {
    match new(class_name, &mut [Value::from(message)]) {
        Ok(o) => Throw(o),
        Err(t) => t,
    }
}

/// `Exception::__construct($message = "", $code = 0, $previous = null)`.
fn exc_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let this = &ctx.this;
    if let Some(m) = a.first() {
        set_prop(this, "message", Value::from(m.string()))?;
    }
    if let Some(c) = a.get(1) {
        set_prop(this, "code", c.clone())?;
    }
    if let Some(p) = a.get(2) {
        set_prop(this, "previous", p.clone())?;
    }
    Ok(NULL)
}

fn exc_props(o: &Value) -> R {
    set_prop(o, "message", Value::from(""))?;
    set_prop(o, "code", Value::Int(0))?;
    set_prop(o, "file", Value::from(""))?;
    set_prop(o, "line", Value::Int(0))?;
    set_prop(o, "previous", NULL)
}

fn exc_get(name: &'static str) -> Method {
    match name {
        "message" => |c, _| Ok(prop(&c.this, "message")),
        "code" => |c, _| Ok(prop(&c.this, "code")),
        "previous" => |c, _| Ok(prop(&c.this, "previous")),
        "file" => |c, _| Ok(prop(&c.this, "file")),
        _ => |c, _| Ok(prop(&c.this, "line")),
    }
}

fn exc_trace(_: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::from(Array::new()))
}

fn exc_trace_text(_: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::from("#0 {main}"))
}

fn exc_text(c: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::from(format!("{}: {}", type_name(&c.this), prop(&c.this, "message").string())))
}

const EXC_METHODS: &[MethodInfo] = &[
    MethodInfo { lower: "__construct", name: "__construct", code: exc_construct, flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "getmessage", name: "getMessage", code: |c, a| exc_get("message")(c, a), flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "getcode", name: "getCode", code: |c, a| exc_get("code")(c, a), flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "getprevious", name: "getPrevious", code: |c, a| exc_get("previous")(c, a), flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "getfile", name: "getFile", code: |c, a| exc_get("file")(c, a), flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "getline", name: "getLine", code: |c, a| exc_get("line")(c, a), flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "gettrace", name: "getTrace", code: exc_trace, flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "gettraceasstring", name: "getTraceAsString", code: exc_trace_text, flags: 0, by_ref: &[], params: &[], attrs: &[] },
    MethodInfo { lower: "__tostring", name: "__toString", code: exc_text, flags: 0, by_ref: &[], params: &[], attrs: &[] },
];

const fn exception(name: &'static str, parent: Option<&'static str>) -> ClassInfo {
    ClassInfo {
        name,
        parent,
        interfaces: if parent.is_none() { &["Throwable"] } else { &[] },
        interface: false,
        methods: if parent.is_none() { EXC_METHODS } else { &[] },
        consts: no_consts,
        props: if parent.is_none() { exc_props } else { no_props },
        statics: |_| None,
        attrs: &[],
        // protected (message, code, file, line) and private (string, trace, previous) in PHP
        hidden: if parent.is_none() { &["message", "string", "code", "file", "line", "trace", "previous"] } else { &[] },
    }
}

const fn interface(name: &'static str) -> ClassInfo {
    ClassInfo { name, parent: None, interfaces: &[], interface: true, methods: &[], consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] }
}

/// PHP's own classes converted code uses: its exceptions (as in PHP 8's manual), and the
/// interfaces classes say they keep.
pub static BUILTIN: &[ClassInfo] = &[
    interface("Throwable"),
    interface("Stringable"),
    interface("JsonSerializable"),
    interface("Countable"),
    interface("ArrayAccess"),
    interface("IteratorAggregate"),
    interface("Traversable"),
    exception("Exception", None),
    exception("Error", None),
    exception("ErrorException", Some("Exception")),
    exception("RuntimeException", Some("Exception")),
    exception("LogicException", Some("Exception")),
    exception("InvalidArgumentException", Some("LogicException")),
    exception("DomainException", Some("LogicException")),
    exception("LengthException", Some("LogicException")),
    exception("OutOfRangeException", Some("LogicException")),
    exception("BadFunctionCallException", Some("LogicException")),
    exception("BadMethodCallException", Some("BadFunctionCallException")),
    exception("OutOfBoundsException", Some("RuntimeException")),
    exception("OverflowException", Some("RuntimeException")),
    exception("UnderflowException", Some("RuntimeException")),
    exception("RangeException", Some("RuntimeException")),
    exception("UnexpectedValueException", Some("RuntimeException")),
    exception("JsonException", Some("Exception")),
    exception("PDOException", Some("RuntimeException")),
    exception("TypeError", Some("Error")),
    exception("ValueError", Some("Error")),
    exception("ArithmeticError", Some("Error")),
    exception("DivisionByZeroError", Some("ArithmeticError")),
    exception("ArgumentCountError", Some("TypeError")),
    exception("UnhandledMatchError", Some("Error")),
    ClassInfo { name: "stdClass", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "ArrayObject", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
    // `exit`: not Throwable, so no catch takes it
    ClassInfo { name: "Phs\\Exit", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
];

#[cfg(test)]
mod tests {
    use super::super::{arr, v};
    use super::*;

    fn point_x(c: &Ctx, _: &mut [Value]) -> R {
        Ok(prop(&c.this, "x"))
    }

    fn point_new(c: &Ctx, a: &mut [Value]) -> R {
        set_prop(&c.this, "x", a.first().cloned().unwrap_or_default())
    }

    fn point_make(c: &Ctx, a: &mut [Value]) -> R {
        // `new static(...)`: the class called
        new(c.class, a)
    }

    fn counter_bump(_: &Ctx, _: &mut [Value]) -> R {
        let n = sget("T\\Counter", "n")?.add(&v(1));
        sset("T\\Counter", "n", n)
    }

    static CLASSES: &[ClassInfo] = &[
        ClassInfo {
            name: "T\\Point",
            parent: None,
            interfaces: &[],
            interface: false,
            methods: &[
                MethodInfo { lower: "__construct", name: "__construct", code: point_new, flags: 0, by_ref: &[], params: &[], attrs: &[] },
                MethodInfo { lower: "x", name: "x", code: point_x, flags: 0, by_ref: &[], params: &[], attrs: &[] },
                MethodInfo { lower: "make", name: "make", code: point_make, flags: STATIC, by_ref: &[], params: &[], attrs: &[] },
            ],
            consts: |n| (n == "ORIGIN").then(|| Ok(v(0))),
            props: |o| set_prop(o, "y", v(7)),
            statics: |_| None,
            attrs: &[],
            hidden: &[],
        },
        ClassInfo { name: "T\\Point3", parent: Some("T\\Point"), interfaces: &[], interface: false, methods: &[], consts: no_consts, props: |o| set_prop(o, "z", v(9)), statics: |_| None, attrs: &[], hidden: &[] },
        ClassInfo { name: "T\\NotFound", parent: Some("RuntimeException"), interfaces: &[], interface: false, methods: &[], consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
        ClassInfo {
            name: "T\\Counter",
            parent: None,
            interfaces: &[],
            interface: false,
            methods: &[MethodInfo { lower: "bump", name: "bump", code: counter_bump, flags: STATIC, by_ref: &[], params: &[], attrs: &[] }],
            consts: no_consts,
            props: no_props,
            statics: |n| (n == "n").then(|| Ok(v(0))),
            attrs: &[],
            hidden: &[],
        },
    ];

    #[test]
    fn objects_classes_and_exceptions() {
        register(CLASSES, &[], &[]);
        begin_request();
        // a handle: both names change one object
        let p = new("t\\point", &mut [v(3)]).unwrap();
        let q = p.clone();
        set_prop(&q, "x", v(4)).unwrap();
        assert_eq!(call(&p, "X", &mut []).unwrap().int(), 4);
        assert_eq!(prop(&p, "y").int(), 7);
        // a child: its parent's constructor and properties, then its own
        let p3 = scall(&Ctx::NONE, "T\\Point3", "make", &mut [v(5)]).unwrap();
        assert_eq!(class_name(&p3).string(), "T\\Point3");
        assert_eq!((prop(&p3, "x").int(), prop(&p3, "y").int(), prop(&p3, "z").int()), (5, 7, 9));
        assert!(instance_of(&p3, "\\T\\Point") && !instance_of(&p, "T\\Point3"));
        assert_eq!(cconst("T\\Point3", "ORIGIN").unwrap().int(), 0);
        assert_eq!(cconst("T\\Point3", "class").unwrap().string(), "T\\Point3");
        // an exception of the site under PHP's own
        let e = Throw(new("T\\NotFound", &mut [v("ไม่พบ"), v(404)]).unwrap());
        assert!(instance_of(&e.0, "RuntimeException") && instance_of(&e.0, "Throwable") && !instance_of(&e.0, "Error"));
        assert_eq!(call(&e.0, "getMessage", &mut []).unwrap().string(), "ไม่พบ");
        assert_eq!(call(&e.0, "getCode", &mut []).unwrap().int(), 404);
        assert_eq!(e.to_string(), "Uncaught T\\NotFound: ไม่พบ");
        // what is not there: PHP's Error
        let missing = call(&p, "nope", &mut []).unwrap_err();
        assert!(instance_of(&missing.0, "Error") && missing.message().contains("undefined method T\\Point::nope()"));
        assert!(new("T\\Nothing", &mut []).is_err());
        assert!(call(&NULL, "x", &mut []).unwrap_err().message().contains("on null"));
        // static properties: one request keeps them, the next starts again
        scall(&Ctx::NONE, "T\\Counter", "bump", &mut []).unwrap();
        scall(&Ctx::NONE, "T\\Counter", "bump", &mut []).unwrap();
        assert_eq!(sget("T\\Counter", "n").unwrap().int(), 2);
        begin_request();
        assert_eq!(sget("T\\Counter", "n").unwrap().int(), 0);
    }

    #[test]
    fn written_into_as_php_writes() {
        // `$b = $a; $b['x']['y'][] = 1;` leaves $a as it was
        let a = arr([(Some(v("k")), v(1))]);
        let mut b = a.clone();
        set_path(&mut b, &[K::Key(v("x")), K::Key(v("y")), K::Push], v(1)).unwrap();
        set_path(&mut b, &[K::Key(v("x")), K::Key(v("y")), K::Push], v(2)).unwrap();
        assert_eq!(f::json_encode(&[a.clone()]).string(), r#"{"k":1}"#);
        assert_eq!(f::json_encode(&[b.clone()]).string(), r#"{"k":1,"x":{"y":[1,2]}}"#);
        // "5" is the key 5
        set_path(&mut b, &[K::Key(v("5"))], v("five")).unwrap();
        assert_eq!(b.at(&v(5)).string(), "five");
        unset_path(&mut b, &[v("x"), v("y")]);
        assert_eq!(f::json_encode(&[b.clone()]).string(), r#"{"k":1,"x":[],"5":"five"}"#);
        // a string is written into a byte at a time, as PHP; [] and a nested write are refused
        let mut s = v("abc");
        set_path(&mut s, &[K::Key(v(0))], v("x")).unwrap();
        set_path(&mut s, &[K::Key(v(5))], v("!")).unwrap();
        assert_eq!(s.string(), "xbc  !");
        assert!(set_path(&mut s, &[K::Push], v("y")).is_err());
        assert!(set_path(&mut s, &[K::Key(v(0)), K::Key(v(1))], v("y")).is_err());
        assert!(set_path(&mut s, &[K::Key(v(1))], v("")).is_err());
        // a property's array, written into (the object is a handle)
        register(CLASSES, &[], &[]);
        let p = new("T\\Point", &mut [v(1)]).unwrap();
        set_prop_path(&p, "cache", &[K::Key(v("t"))], v(1)).unwrap();
        set_prop_path(&p, "cache", &[K::Key(v("u"))], v(2)).unwrap();
        assert_eq!(f::json_encode(&[prop(&p, "cache")]).string(), r#"{"t":1,"u":2}"#);
    }
}
