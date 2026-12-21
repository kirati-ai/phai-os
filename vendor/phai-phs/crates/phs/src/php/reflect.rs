//! PHP's Reflection for a site converted from PHP (phs_blueprint พ4 ก4.3): `ReflectionClass`,
//! `ReflectionMethod`, `ReflectionParameter`, `ReflectionNamedType`, `ReflectionUnionType`,
//! `ReflectionAttribute`, `ReflectionException` and `Attribute`, read from what `phs convert` wrote
//! for each class (rt's `ClassInfo`/`MethodInfo`: parameters with their types and defaults,
//! attributes with their arguments). What a site reads its routes and forms with (Phai ERP's
//! Router and Validator); written from PHP's manual, as far as a site uses it.
//!
//! What if: a class or method that is not there (ReflectionException, PHP's words), a named
//! argument an attribute's constructor does not have (Error, as PHP), a default asked for where
//! there is none (ReflectionException), PHP's own classes (no parameters known: empty lists, as
//! there is nothing to read), a parameter `Foo $x = null` (it allows null, as PHP).

use super::prelude::*;
use super::rt::{self, AttrInfo, ClassInfo, Ctx, MethodInfo, ParamInfo, ABSTRACT, PRIVATE, PROTECTED, STATIC};

const IS_STATIC: i64 = 16;
const IS_PUBLIC: i64 = 1;
const IS_PROTECTED: i64 = 2;
const IS_PRIVATE: i64 = 4;
const IS_ABSTRACT: i64 = 64;
const IS_FINAL: i64 = 32;
/// `ReflectionAttribute::IS_INSTANCEOF`.
const IS_INSTANCEOF: i64 = 2;

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(NULL)
}

fn exc(msg: String) -> Throw {
    rt::error("ReflectionException", &msg)
}

fn class_of(v: &Value) -> Result<&'static ClassInfo, Throw> {
    let name = match v {
        Value::Obj(o) => return Ok(o.class),
        v => v.to_string(),
    };
    rt::class(name.trim_start_matches('\\')).ok_or_else(|| exc(format!("Class \"{name}\" does not exist")))
}

fn this_class(ctx: &Ctx) -> Result<&'static ClassInfo, Throw> {
    class_of(&rt::prop(&ctx.this, "name"))
}

/// The method a ReflectionMethod (or a ReflectionParameter's) stands for.
fn this_method(obj: &Value) -> Result<(&'static ClassInfo, &'static MethodInfo), Throw> {
    let c = class_of(&rt::prop(obj, "class"))?;
    let name = rt::prop(obj, "\0method").to_string();
    let name = if name.is_empty() { rt::prop(obj, "name").to_string() } else { name };
    rt::find_method(c, &name).ok_or_else(|| exc(format!("Method {}::{name}() does not exist", c.name)))
}

fn new_of(class: &str, props: &[(&str, Value)]) -> R {
    let o = rt::new_bare(class)?;
    for (k, v) in props {
        rt::set_prop(&o, k, v.clone())?;
    }
    Ok(o)
}

fn reflect_class(c: &ClassInfo) -> R {
    new_of("ReflectionClass", &[("name", v(c.name))])
}

fn reflect_method(c: &'static ClassInfo, m: &MethodInfo) -> R {
    new_of("ReflectionMethod", &[("name", v(m.name)), ("class", v(c.name))])
}

/// `$args` laid out for a method: each named one put where its parameter is (the ones between
/// given their defaults), the rest after one another; an unknown name is PHP's Error.
pub fn args_by_name(m: Option<&MethodInfo>, given: &Value) -> Result<Vec<Value>, Throw> {
    let Value::Array(a) = given else { return Ok(Vec::new()) };
    let mut out: Vec<Option<Value>> = Vec::new();
    for (k, x) in a.iter() {
        match k {
            Key::Int(_) => out.push(Some(x.clone())),
            Key::Str(n) => {
                let Some(m) = m else {
                    out.push(Some(x.clone()));
                    continue;
                };
                let Some(i) = m.params.iter().position(|p| p.name == &**n) else {
                    return Err(rt::error("Error", &format!("Unknown named parameter ${n}")));
                };
                if out.len() <= i {
                    out.resize(i + 1, None);
                }
                out[i] = Some(x.clone());
            }
        }
    }
    let mut done = Vec::with_capacity(out.len());
    for (i, x) in out.into_iter().enumerate() {
        done.push(match x {
            Some(x) => x,
            None => match m.and_then(|m| m.params.get(i)).and_then(|p| p.default) {
                Some(d) => d()?,
                None => NULL,
            },
        });
    }
    Ok(done)
}

/// The ReflectionAttribute objects of a list, filtered as `getAttributes($name, $flags)` asks.
fn attributes(list: &'static [AttrInfo], a: &[Value], owner: &[(&str, Value)]) -> R {
    let want = match arg(a, 0) {
        Value::Null => None,
        n => Some(n.to_string().trim_start_matches('\\').to_string()),
    };
    let flags = arg(a, 1).int();
    let mut out = Vec::new();
    for (i, at) in list.iter().enumerate() {
        let keep = match &want {
            None => true,
            Some(w) if flags & IS_INSTANCEOF != 0 => rt::class(at.name).is_some_and(|c| rt::is_a(c, w)),
            Some(w) => at.name.eq_ignore_ascii_case(w),
        };
        if keep {
            let mut props: Vec<(&str, Value)> = owner.to_vec();
            props.push(("\0attr", Value::Int(i as i64)));
            out.push(new_of("ReflectionAttribute", &props)?);
        }
    }
    Ok(Value::from(Array::from_values(out)))
}

/// The attribute list a ReflectionAttribute came from.
fn attr_of(this: &Value) -> Result<&'static AttrInfo, Throw> {
    let i = rt::prop(this, "\0attr").int() as usize;
    let on = rt::prop(this, "\0on").to_string();
    let c = class_of(&rt::prop(this, "\0class"))?;
    let list: &'static [AttrInfo] = match on.as_str() {
        "class" => c.attrs,
        "method" | "param" => {
            let name = rt::prop(this, "\0method").to_string();
            let (_, m) = rt::find_method(c, &name).ok_or_else(|| exc(format!("Method {}::{name}() does not exist", c.name)))?;
            if on == "param" {
                let p = rt::prop(this, "\0pos").int() as usize;
                m.params.get(p).map(|p| p.attrs).unwrap_or(&[])
            } else {
                m.attrs
            }
        }
        _ => &[],
    };
    list.get(i).ok_or_else(|| exc("Attribute not found".into()))
}

// ---- ReflectionClass ---------------------------------------------------------------------

fn rc_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = class_of(&arg(a, 0))?;
    rt::set_prop(&ctx.this, "name", v(c.name))
}

fn rc_name(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "name"))
}

fn rc_short(ctx: &Ctx, _: &mut [Value]) -> R {
    let n = rt::prop(&ctx.this, "name").to_string();
    Ok(v(n.rsplit('\\').next().unwrap_or("")))
}

fn rc_namespace(ctx: &Ctx, _: &mut [Value]) -> R {
    let n = rt::prop(&ctx.this, "name").to_string();
    Ok(v(n.rsplit_once('\\').map(|(ns, _)| ns).unwrap_or("")))
}

fn rc_is_interface(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(this_class(ctx)?.interface))
}

fn rc_is_instantiable(ctx: &Ctx, _: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    let ctor_private = rt::find_method(c, "__construct").is_some_and(|(_, m)| m.flags & (PRIVATE | PROTECTED) != 0);
    Ok(Value::Bool(!c.interface && !ctor_private))
}

fn rc_parent(ctx: &Ctx, _: &mut [Value]) -> R {
    match this_class(ctx)?.parent.and_then(rt::class) {
        Some(p) => reflect_class(p),
        None => Ok(Value::Bool(false)),
    }
}

fn rc_is_subclass_of(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    let other = class_of(&arg(a, 0))?;
    Ok(Value::Bool(!std::ptr::eq(c, other) && rt::is_a(c, other.name)))
}

fn rc_implements(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    let other = class_of(&arg(a, 0))?;
    if !other.interface {
        return Err(exc(format!("{} is not an interface", other.name)));
    }
    Ok(Value::Bool(rt::is_a(c, other.name)))
}

fn rc_is_instance(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    Ok(Value::Bool(rt::instance_of(&arg(a, 0), c.name)))
}

fn rc_has_method(ctx: &Ctx, a: &mut [Value]) -> R {
    Ok(Value::Bool(rt::find_method(this_class(ctx)?, &arg(a, 0).to_string()).is_some()))
}

fn rc_get_method(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    let name = arg(a, 0).to_string();
    match rt::find_method(c, &name) {
        Some((k, m)) => reflect_method(k, m),
        None => Err(exc(format!("Method {}::{name}() does not exist", c.name))),
    }
}

/// Whether a method's flags pass `getMethods($filter)`.
fn passes(m: &MethodInfo, filter: Option<i64>) -> bool {
    let Some(f) = filter else { return true };
    let mut have = 0;
    have |= if m.flags & PRIVATE != 0 {
        IS_PRIVATE
    } else if m.flags & PROTECTED != 0 {
        IS_PROTECTED
    } else {
        IS_PUBLIC
    };
    if m.flags & STATIC != 0 {
        have |= IS_STATIC;
    }
    if m.flags & ABSTRACT != 0 {
        have |= IS_ABSTRACT;
    }
    have & f & !IS_FINAL != 0
}

fn rc_get_methods(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    let filter = match arg(a, 0) {
        Value::Null => None,
        f => Some(f.int()),
    };
    // the class's own first, in the order written, then each parent's it has not written again
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut at = Some(c);
    let mut depth = 0;
    while let Some(k) = at {
        for m in k.methods {
            if seen.insert(m.lower) && passes(m, filter) {
                out.push(reflect_method(k, m)?);
            }
        }
        depth += 1;
        at = if depth > 64 { None } else { k.parent.and_then(rt::class) };
    }
    Ok(Value::from(Array::from_values(out)))
}

fn rc_constructor(ctx: &Ctx, _: &mut [Value]) -> R {
    match rt::find_method(this_class(ctx)?, "__construct") {
        Some((k, m)) => reflect_method(k, m),
        None => Ok(NULL),
    }
}

fn rc_new_instance(ctx: &Ctx, a: &mut [Value]) -> R {
    rt::new(this_class(ctx)?.name, a)
}

fn rc_new_instance_args(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    let ctor = rt::find_method(c, "__construct").map(|(_, m)| m);
    let mut args = args_by_name(ctor, &arg(a, 0))?;
    rt::new(c.name, &mut args)
}

fn rc_new_bare(ctx: &Ctx, _: &mut [Value]) -> R {
    rt::new_bare(this_class(ctx)?.name)
}

fn rc_attributes(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    attributes(c.attrs, a, &[("\0on", v("class")), ("\0class", v(c.name))])
}

fn rc_constant(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    match rt::cconst(c.name, &arg(a, 0).to_string()) {
        Ok(x) => Ok(x),
        Err(_) => Ok(Value::Bool(false)),
    }
}

fn rc_has_constant(ctx: &Ctx, a: &mut [Value]) -> R {
    let c = this_class(ctx)?;
    Ok(Value::Bool(rt::cconst(c.name, &arg(a, 0).to_string()).is_ok()))
}

// ---- ReflectionMethod --------------------------------------------------------------------

fn rm_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    // (object|class, name) or ("Class::method")
    let (c, name) = match (arg(a, 0), a.len()) {
        (Value::Str(s), 1) => match s.split_once("::") {
            Some((c, m)) => (class_of(&v(c))?, m.to_string()),
            None => return Err(exc(format!("ReflectionMethod::__construct(): Argument #1 ($objectOrMethod) must be a valid method name"))),
        },
        (c, _) => (class_of(&c)?, arg(a, 1).to_string()),
    };
    let (k, m) = rt::find_method(c, &name).ok_or_else(|| exc(format!("Method {}::{name}() does not exist", c.name)))?;
    rt::set_prop(&ctx.this, "name", v(m.name))?;
    rt::set_prop(&ctx.this, "class", v(k.name))
}

fn rm_name(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "name"))
}

fn rm_declaring(ctx: &Ctx, _: &mut [Value]) -> R {
    let (c, _) = this_method(&ctx.this)?;
    reflect_class(c)
}

fn rm_params(ctx: &Ctx, _: &mut [Value]) -> R {
    let (c, m) = this_method(&ctx.this)?;
    let mut out = Vec::new();
    for (i, p) in m.params.iter().enumerate() {
        out.push(new_of("ReflectionParameter", &[("name", v(p.name)), ("class", v(c.name)), ("\0method", v(m.name)), ("\0pos", Value::Int(i as i64))])?);
    }
    Ok(Value::from(Array::from_values(out)))
}

fn rm_count(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(this_method(&ctx.this)?.1.params.len() as i64))
}

fn rm_required(ctx: &Ctx, _: &mut [Value]) -> R {
    let (_, m) = this_method(&ctx.this)?;
    // up to the last one without a default
    Ok(Value::Int(m.params.iter().rposition(|p| p.default.is_none() && !p.variadic).map_or(0, |i| i + 1) as i64))
}

fn rm_attributes(ctx: &Ctx, a: &mut [Value]) -> R {
    let (c, m) = this_method(&ctx.this)?;
    attributes(m.attrs, a, &[("\0on", v("method")), ("\0class", v(c.name)), ("\0method", v(m.name))])
}

fn call_method(c: &'static ClassInfo, m: &MethodInfo, obj: Value, args: &mut [Value]) -> R {
    if m.flags & STATIC != 0 {
        (m.code)(&Ctx { this: NULL, class: c.name }, args)
    } else {
        if !rt::instance_of(&obj, c.name) {
            return Err(exc("Given object is not an instance of the class this method was declared in".into()));
        }
        let class = match &obj {
            Value::Obj(o) => o.class.name,
            _ => c.name,
        };
        (m.code)(&Ctx { this: obj, class }, args)
    }
}

fn rm_invoke(ctx: &Ctx, a: &mut [Value]) -> R {
    let (c, m) = this_method(&ctx.this)?;
    let obj = arg(a, 0);
    let mut rest: Vec<Value> = a.iter().skip(1).cloned().collect();
    call_method(c, m, obj, &mut rest)
}

fn rm_invoke_args(ctx: &Ctx, a: &mut [Value]) -> R {
    let (c, m) = this_method(&ctx.this)?;
    let mut args = args_by_name(Some(m), &arg(a, 1))?;
    call_method(c, m, arg(a, 0), &mut args)
}

fn rm_flag(ctx: &Ctx, test: fn(u8) -> bool) -> R {
    Ok(Value::Bool(test(this_method(&ctx.this)?.1.flags)))
}

fn rm_static(ctx: &Ctx, _: &mut [Value]) -> R {
    rm_flag(ctx, |f| f & STATIC != 0)
}

fn rm_public(ctx: &Ctx, _: &mut [Value]) -> R {
    rm_flag(ctx, |f| f & (PRIVATE | PROTECTED) == 0)
}

fn rm_private(ctx: &Ctx, _: &mut [Value]) -> R {
    rm_flag(ctx, |f| f & PRIVATE != 0)
}

fn rm_protected(ctx: &Ctx, _: &mut [Value]) -> R {
    rm_flag(ctx, |f| f & PROTECTED != 0)
}

fn rm_abstract(ctx: &Ctx, _: &mut [Value]) -> R {
    rm_flag(ctx, |f| f & ABSTRACT != 0)
}

fn rm_is_constructor(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(rt::prop(&ctx.this, "name").to_string().eq_ignore_ascii_case("__construct")))
}

fn no_op(_: &Ctx, _: &mut [Value]) -> R {
    Ok(NULL)
}

fn no_doc(_: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(false))
}

// ---- ReflectionParameter -----------------------------------------------------------------

fn this_param(this: &Value) -> Result<(&'static ClassInfo, &'static MethodInfo, &'static ParamInfo, usize), Throw> {
    let (c, m) = this_method(this)?;
    let i = rt::prop(this, "\0pos").int() as usize;
    let p = m.params.get(i).ok_or_else(|| exc("The parameter specified by its offset could not be found".into()))?;
    Ok((c, m, p, i))
}

fn rp_name(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "name"))
}

fn rp_position(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(this_param(&ctx.this)?.3 as i64))
}

/// A parameter's type, and whether its default is null (`Foo $x = null` allows null).
fn type_value(ty: &str, null_default: bool) -> R {
    if ty.is_empty() {
        return Ok(NULL);
    }
    if ty.contains('|') {
        let parts: Vec<Value> = ty.split('|').map(|t| new_of("ReflectionNamedType", &[("\0type", v(t))])).collect::<Result<_, _>>()?;
        return new_of("ReflectionUnionType", &[("\0type", v(ty)), ("\0types", Value::from(Array::from_values(parts)))]);
    }
    let t = if null_default && !ty.starts_with('?') && !matches!(ty, "mixed" | "null") { format!("?{ty}") } else { ty.to_string() };
    new_of("ReflectionNamedType", &[("\0type", v(t.as_str()))])
}

fn null_default(p: &ParamInfo) -> bool {
    p.default.is_some_and(|d| matches!(d(), Ok(Value::Null)))
}

fn rp_type(ctx: &Ctx, _: &mut [Value]) -> R {
    let (_, _, p, _) = this_param(&ctx.this)?;
    type_value(p.ty, null_default(p))
}

fn rp_has_type(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(!this_param(&ctx.this)?.2.ty.is_empty()))
}

fn rp_allows_null(ctx: &Ctx, _: &mut [Value]) -> R {
    let (_, _, p, _) = this_param(&ctx.this)?;
    Ok(Value::Bool(p.ty.is_empty() || allows_null(p.ty) || null_default(p)))
}

fn rp_optional(ctx: &Ctx, _: &mut [Value]) -> R {
    let (_, m, _, i) = this_param(&ctx.this)?;
    // optional when it and every one after it may be left out
    Ok(Value::Bool(m.params[i..].iter().all(|p| p.default.is_some() || p.variadic)))
}

fn rp_has_default(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(this_param(&ctx.this)?.2.default.is_some()))
}

fn rp_default(ctx: &Ctx, _: &mut [Value]) -> R {
    match this_param(&ctx.this)?.2.default {
        Some(d) => d(),
        None => Err(exc("Internal error: Failed to retrieve the default value".into())),
    }
}

fn rp_variadic(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(this_param(&ctx.this)?.2.variadic))
}

fn rp_by_ref(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(this_param(&ctx.this)?.2.by_ref))
}

fn rp_attributes(ctx: &Ctx, a: &mut [Value]) -> R {
    let (c, m, p, i) = this_param(&ctx.this)?;
    attributes(p.attrs, a, &[("\0on", v("param")), ("\0class", v(c.name)), ("\0method", v(m.name)), ("\0pos", Value::Int(i as i64))])
}

fn rp_declaring_class(ctx: &Ctx, _: &mut [Value]) -> R {
    reflect_class(this_param(&ctx.this)?.0)
}

fn rp_declaring_function(ctx: &Ctx, _: &mut [Value]) -> R {
    let (c, m, _, _) = this_param(&ctx.this)?;
    reflect_method(c, m)
}

// ---- ReflectionNamedType, ReflectionUnionType --------------------------------------------

const OWN_TYPES: &[&str] = &["int", "float", "string", "bool", "array", "mixed", "callable", "iterable", "object", "void", "null", "false", "true", "never"];

fn allows_null(ty: &str) -> bool {
    ty.starts_with('?') || ty.split('|').any(|t| matches!(t, "null" | "mixed"))
}

fn rt_name(ctx: &Ctx, _: &mut [Value]) -> R {
    let t = rt::prop(&ctx.this, "\0type").to_string();
    Ok(v(t.trim_start_matches('?')))
}

fn rt_allows_null(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(allows_null(&rt::prop(&ctx.this, "\0type").to_string())))
}

fn rt_builtin(ctx: &Ctx, _: &mut [Value]) -> R {
    let t = rt::prop(&ctx.this, "\0type").to_string();
    Ok(Value::Bool(OWN_TYPES.contains(&t.trim_start_matches('?'))))
}

fn rt_text(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "\0type"))
}

fn ru_types(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "\0types"))
}

// ---- ReflectionAttribute, Attribute ------------------------------------------------------

fn ra_name(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(v(attr_of(&ctx.this)?.name))
}

fn ra_args(ctx: &Ctx, _: &mut [Value]) -> R {
    (attr_of(&ctx.this)?.args)()
}

fn ra_new(ctx: &Ctx, _: &mut [Value]) -> R {
    let at = attr_of(&ctx.this)?;
    let c = rt::class(at.name).ok_or_else(|| rt::error("Error", &format!("Attribute class \"{}\" not found", at.name)))?;
    let ctor = rt::find_method(c, "__construct").map(|(_, m)| m);
    let mut args = args_by_name(ctor, &(at.args)()?)?;
    rt::new(c.name, &mut args)
}

fn attribute_new(ctx: &Ctx, a: &mut [Value]) -> R {
    let flags = if a.is_empty() { Value::Int(63) } else { arg(a, 0) };
    rt::set_prop(&ctx.this, "flags", flags)
}

fn attribute_consts(n: &str) -> Option<R> {
    Some(Ok(Value::Int(match n {
        "TARGET_CLASS" => 1,
        "TARGET_FUNCTION" => 2,
        "TARGET_METHOD" => 4,
        "TARGET_PROPERTY" => 8,
        "TARGET_CLASS_CONSTANT" => 16,
        "TARGET_PARAMETER" => 32,
        "TARGET_ALL" => 63,
        "IS_REPEATABLE" => 64,
        _ => return None,
    })))
}

fn method_consts(n: &str) -> Option<R> {
    Some(Ok(Value::Int(match n {
        "IS_STATIC" => IS_STATIC,
        "IS_PUBLIC" => IS_PUBLIC,
        "IS_PROTECTED" => IS_PROTECTED,
        "IS_PRIVATE" => IS_PRIVATE,
        "IS_ABSTRACT" => IS_ABSTRACT,
        "IS_FINAL" => IS_FINAL,
        _ => return None,
    })))
}

fn attr_consts(n: &str) -> Option<R> {
    (n == "IS_INSTANCEOF").then_some(Ok(Value::Int(IS_INSTANCEOF)))
}

fn no_consts(_: &str) -> Option<R> {
    None
}

fn no_props(_: &Value) -> R {
    Ok(NULL)
}

macro_rules! m {
    ($lower:expr, $name:expr, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
}

const fn class(name: &'static str, parent: Option<&'static str>, methods: &'static [MethodInfo], consts: fn(&str) -> Option<R>) -> ClassInfo {
    ClassInfo { name, parent, interfaces: &[], interface: false, methods, consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] }
}

/// PHP's Reflection classes, chained into rt's table.
pub static CLASSES: &[ClassInfo] = &[
    class("ReflectionException", Some("Exception"), &[], no_consts),
    class("Attribute", None, &[m!("__construct", "__construct", attribute_new)], attribute_consts),
    class(
        "ReflectionClass",
        None,
        &[
            m!("__construct", "__construct", rc_construct),
            m!("getname", "getName", rc_name),
            m!("getshortname", "getShortName", rc_short),
            m!("getnamespacename", "getNamespaceName", rc_namespace),
            m!("isinterface", "isInterface", rc_is_interface),
            m!("isinstantiable", "isInstantiable", rc_is_instantiable),
            m!("getparentclass", "getParentClass", rc_parent),
            m!("issubclassof", "isSubclassOf", rc_is_subclass_of),
            m!("implementsinterface", "implementsInterface", rc_implements),
            m!("isinstance", "isInstance", rc_is_instance),
            m!("hasmethod", "hasMethod", rc_has_method),
            m!("getmethod", "getMethod", rc_get_method),
            m!("getmethods", "getMethods", rc_get_methods),
            m!("getconstructor", "getConstructor", rc_constructor),
            m!("newinstance", "newInstance", rc_new_instance),
            m!("newinstanceargs", "newInstanceArgs", rc_new_instance_args),
            m!("newinstancewithoutconstructor", "newInstanceWithoutConstructor", rc_new_bare),
            m!("getattributes", "getAttributes", rc_attributes),
            m!("getconstant", "getConstant", rc_constant),
            m!("hasconstant", "hasConstant", rc_has_constant),
            m!("getdoccomment", "getDocComment", no_doc),
        ],
        no_consts,
    ),
    class(
        "ReflectionMethod",
        None,
        &[
            m!("__construct", "__construct", rm_construct),
            m!("getname", "getName", rm_name),
            m!("getdeclaringclass", "getDeclaringClass", rm_declaring),
            m!("getparameters", "getParameters", rm_params),
            m!("getnumberofparameters", "getNumberOfParameters", rm_count),
            m!("getnumberofrequiredparameters", "getNumberOfRequiredParameters", rm_required),
            m!("getattributes", "getAttributes", rm_attributes),
            m!("invoke", "invoke", rm_invoke),
            m!("invokeargs", "invokeArgs", rm_invoke_args),
            m!("isstatic", "isStatic", rm_static),
            m!("ispublic", "isPublic", rm_public),
            m!("isprivate", "isPrivate", rm_private),
            m!("isprotected", "isProtected", rm_protected),
            m!("isabstract", "isAbstract", rm_abstract),
            m!("isconstructor", "isConstructor", rm_is_constructor),
            m!("setaccessible", "setAccessible", no_op),
            m!("getdoccomment", "getDocComment", no_doc),
        ],
        method_consts,
    ),
    class(
        "ReflectionParameter",
        None,
        &[
            m!("getname", "getName", rp_name),
            m!("getposition", "getPosition", rp_position),
            m!("gettype", "getType", rp_type),
            m!("hastype", "hasType", rp_has_type),
            m!("allowsnull", "allowsNull", rp_allows_null),
            m!("isoptional", "isOptional", rp_optional),
            m!("isdefaultvalueavailable", "isDefaultValueAvailable", rp_has_default),
            m!("getdefaultvalue", "getDefaultValue", rp_default),
            m!("isvariadic", "isVariadic", rp_variadic),
            m!("ispassedbyreference", "isPassedByReference", rp_by_ref),
            m!("getattributes", "getAttributes", rp_attributes),
            m!("getdeclaringclass", "getDeclaringClass", rp_declaring_class),
            m!("getdeclaringfunction", "getDeclaringFunction", rp_declaring_function),
        ],
        no_consts,
    ),
    class("ReflectionType", None, &[m!("allowsnull", "allowsNull", rt_allows_null), m!("__tostring", "__toString", rt_text)], no_consts),
    class("ReflectionNamedType", Some("ReflectionType"), &[m!("getname", "getName", rt_name), m!("isbuiltin", "isBuiltin", rt_builtin)], no_consts),
    class("ReflectionUnionType", Some("ReflectionType"), &[m!("gettypes", "getTypes", ru_types)], no_consts),
    class(
        "ReflectionAttribute",
        None,
        &[m!("getname", "getName", ra_name), m!("getarguments", "getArguments", ra_args), m!("newinstance", "newInstance", ra_new)],
        attr_consts,
    ),
];
