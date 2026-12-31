//! The TypeScript of what serde makes of a crate's types (REXC.md, "JSON types"): `json.gen.ts`, for the types with
//! `#[derive(rexc::Json)]`, and `commands.gen.ts`, the client of its `#[rexc::commands]`. The types are read from source, as every declaration is, and `serde_derive_internals`,
//! the parser of serde's own derives, says what their attributes mean.

mod commands;
mod fields;
mod names;
mod typescript;

use crate::coded;
use crate::project::Project;
use names::{Found, Scope};
use rexc_decl::{codes, derives_serde, json_attribute, CommandsDecl, Diagnostic, JsonAttribute, JsonDecl};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use syn::spanned::Spanned;
use typescript::{Printer, Property, Ts, JSON_VALUE, JSON_VALUE_TYPE};

/// Which way a value goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// What Rust writes.
    Out,
    /// What Rust accepts.
    In,
}

struct Described<'a> {
    owner: &'a Project,
    decl: &'a JsonDecl,
    parameters: Vec<String>,
    /// What Rust writes and what it accepts: one of them is missing for a type that only goes one way.
    out: Option<Ts>,
    input: Option<Ts>,
}

pub(crate) struct Reader<'a> {
    projects: &'a BTreeMap<&'a Path, &'a Project>,
    /// The types that something names and that are not described yet.
    pending: Vec<(&'a Project, &'a JsonDecl)>,
}

/// The crate's `json.gen.ts` and `commands.gen.ts`, by the name in them: its types with `rexc::Json` and those of its
/// dependencies that these or its commands name, and the client of the commands. A crate with neither has no files.
pub(crate) fn files<'a>(
    project: &'a Project,
    projects: &'a BTreeMap<&'a Path, &'a Project>,
    header: &str,
) -> Result<Vec<(&'static str, String)>, String> {
    // The tests' are theirs alone ([`test_files()`]).
    let types = project.declarations.json_types.iter().filter(|decl| !decl.test);
    let commands = project.declarations.commands.iter().filter(|decl| !decl.test);
    files_of(project, projects, header, &project.typescript_file, types.collect(), commands.collect())
}

/// The same files for what the tests in `file` declare, named after `template`: the client of its commands, and the types
/// that these or `file` have, wherever they are declared.
pub(crate) fn test_files<'a>(
    project: &'a Project,
    projects: &'a BTreeMap<&'a Path, &'a Project>,
    header: &str,
    template: &str,
    file: &str,
) -> Result<Vec<(&'static str, String)>, String> {
    let types = project.declarations.json_types.iter().filter(|decl| decl.test && decl.file == file);
    let commands = project.declarations.commands.iter().filter(|decl| decl.test && decl.file == file);
    files_of(project, projects, header, template, types.collect(), commands.collect())
}

fn files_of<'a>(
    project: &'a Project,
    projects: &'a BTreeMap<&'a Path, &'a Project>,
    header: &str,
    template: &str,
    types: Vec<&'a JsonDecl>,
    commands: Vec<&'a CommandsDecl>,
) -> Result<Vec<(&'static str, String)>, String> {
    if types.is_empty() && commands.is_empty() {
        return Ok(Vec::new());
    }
    let pending = types.into_iter().rev().map(|decl| (project, decl)).collect();
    let mut reader = Reader { projects, pending };
    let clients = commands::read(project, commands, &mut reader)?;
    let mut types: BTreeMap<String, Described> = BTreeMap::new();
    while let Some((owner, decl)) = reader.pending.pop() {
        let name = decl.name();
        if let Some(known) = types.get(&name) {
            if std::ptr::eq(known.decl, decl) {
                continue;
            }
            let place = |owner: &Project, decl: &JsonDecl| format!("`{}` ({})", owner.name, decl.file);
            return Err(coded(
                codes::DUPLICATE_TYPE,
                &name,
                format!("{} and {} both declare it", place(known.owner, known.decl), place(owner, decl)),
                "rename one: TypeScript has one name for each type with `rexc::Json`",
            ));
        }
        let described = reader.describe(owner, decl).map_err(|error| error.within(name.clone()).in_file(&decl.file))?;
        types.insert(name, described);
    }
    write(&types, &clients, header, template)
}

fn write(
    types: &BTreeMap<String, Described>,
    clients: &[commands::Client],
    header: &str,
    template: &str,
) -> Result<Vec<(&'static str, String)>, String> {
    // The types that accept something else than they write, themselves or through one they name.
    let mut inputs: BTreeSet<String> = types
        .iter()
        .filter(|(_, ty)| ty.out.is_some() && ty.input.is_some() && ty.out != ty.input)
        .map(|(name, _)| name.clone())
        .collect();
    loop {
        let reaches = |ty: &Described| {
            ty.out.is_some() && ty.input.as_ref().is_some_and(|input| !input.names().is_disjoint(&inputs))
        };
        let more: Vec<_> =
            types.iter().filter(|(name, ty)| !inputs.contains(*name) && reaches(ty)).map(|(n, _)| n.clone()).collect();
        if more.is_empty() {
            break;
        }
        inputs.extend(more);
    }
    let mut namespace = "RexcInputs".to_string();
    while types.contains_key(&namespace) {
        namespace.push('_');
    }
    let every = || types.values().flat_map(|ty| ty.out.iter().chain(&ty.input));
    let mut partial = false;
    every().for_each(|ty| ty.each(&mut |part| partial |= matches!(part, Ts::Partial(_))));
    let any = every().chain(clients.iter().flat_map(commands::Client::types)).any(|ty| ty.mentions(JSON_VALUE));
    for (used, name) in [(any, JSON_VALUE), (partial, "Partial")] {
        if used && types.contains_key(name) {
            return Err(coded(
                codes::RESERVED_NAME,
                name,
                format!("the generated TypeScript uses a type named `{name}`"),
                "rename the Rust type",
            ));
        }
    }

    let none = BTreeSet::new();
    let mut out = format!("// {header}\n");
    if any {
        out.push_str(&format!("\n/** Any JSON. */\n{JSON_VALUE_TYPE}\n"));
    }
    let (written, accepted) = (
        Printer { inputs: &none, namespace: &namespace, from: "" },
        Printer { inputs: &inputs, namespace: &namespace, from: "" },
    );
    let docs = |ty: &Described| rexc_decl::doc_text(&ty.decl.item.attrs);
    for (name, ty) in types {
        out.push('\n');
        out.push_str(&match (&ty.out, &ty.input) {
            (Some(shape), _) => written.declaration(name, &ty.parameters, docs(ty).as_deref(), shape),
            (None, Some(shape)) => accepted.declaration(name, &ty.parameters, docs(ty).as_deref(), shape),
            (None, None) => unreachable!("a described type goes at least one way"),
        });
    }
    if !inputs.is_empty() {
        out.push_str("\n/** What Rust accepts, for each type where that is not what it writes. */\n");
        out.push_str(&format!("export declare namespace {namespace} {{\n"));
        for (index, name) in inputs.iter().enumerate() {
            let ty = &types[name];
            let shape = ty.input.as_ref().expect("a type that accepts something");
            let text = accepted.declaration(name, &ty.parameters, docs(ty).as_deref(), shape);
            if index > 0 {
                out.push('\n');
            }
            for line in text.lines() {
                out.push_str(format!("  {line}").trim_end());
                out.push('\n');
            }
        }
        out.push_str("}\n");
    }
    let mut files = Vec::new();
    let has_types = any || !types.is_empty();
    if has_types {
        files.push(("json", out));
    }
    if !clients.is_empty() {
        let import = has_types.then(|| crate::typescript::file_names::import(template, "json"));
        let written = Printer { inputs: &none, namespace: &namespace, from: "Json." };
        let accepted = Printer { inputs: &inputs, namespace: &namespace, from: "Json." };
        files.push(("commands", commands::file(clients, header, import.as_deref(), &written, &accepted)));
    }
    Ok(files)
}

impl<'a> Reader<'a> {
    fn describe(&mut self, owner: &'a Project, decl: &'a JsonDecl) -> Result<Described<'a>, Diagnostic> {
        let item = &decl.item;
        let parameters: Vec<String> = item.generics.type_params().map(|p| p.ident.to_string()).collect();
        if let Some(parameter) = item.generics.const_params().next() {
            return Err(Diagnostic::new(codes::TYPE_SHAPE, parameter.span(), "TypeScript has no const parameters")
                .help("give the type `#[rexc(json = \"...\")]` with the type whose JSON it has"));
        }
        let scope = Scope { owner, module: &decl.module, imports: &decl.imports, parameters: &parameters };
        let attribute = json_attribute(&item.attrs)?;
        let (mut writes, mut accepts) =
            (derives_serde(&item.attrs, "Serialize"), derives_serde(&item.attrs, "Deserialize"));
        if attribute.is_some() {
            (writes, accepts) = (true, true);
        } else if !writes && !accepts {
            return Err(Diagnostic::new(
                codes::JSON_SHAPE,
                item.ident.span(),
                "it derives neither `Serialize` nor `Deserialize`, so its JSON is what code writes that Rexc can't read",
            )
            .help(
                "derive them, or say what that code writes: `#[rexc(json = \"String\")]` for the JSON of another type, \
                 `#[rexc(json)]` for that of its fields and `#[serde(...)]` attributes",
            ));
        }
        let (mut out, mut input) = (None, None);
        for (goes, way, shape) in [(writes, Way::Out, &mut out), (accepts, Way::In, &mut input)] {
            if goes {
                *shape = Some(match &attribute {
                    Some(JsonAttribute::As(ty)) => self.ty(&scope, ty, way)?,
                    _ => self.container(&scope, item, way)?,
                });
            }
        }
        Ok(Described { owner, decl, parameters, out, input })
    }

    /// The JSON of a Rust type that `scope` names.
    fn ty(&mut self, scope: &Scope<'a, '_>, ty: &syn::Type, way: Way) -> Result<Ts, Diagnostic> {
        let unknown = |message: String| {
            Diagnostic::new(codes::JSON_SHAPE, ty.span(), message)
                .help("say whose JSON it has, on the field: `#[rexc(json = \"String\")]`")
        };
        let quoted = rexc_decl::quote_type(ty);
        let path = match ty {
            syn::Type::Paren(inner) => return self.ty(scope, &inner.elem, way),
            syn::Type::Group(inner) => return self.ty(scope, &inner.elem, way),
            syn::Type::Reference(inner) => return self.ty(scope, &inner.elem, way),
            syn::Type::Slice(inner) => return Ok(Ts::Array(Box::new(self.ty(scope, &inner.elem, way)?))),
            syn::Type::Array(array) => {
                let element = self.ty(scope, &array.elem, way)?;
                // Past a handful, the length says less than the list of its elements hides.
                let length = match &array.len {
                    syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(length), .. }) => length.base10_parse().ok(),
                    _ => None,
                };
                return Ok(match length {
                    Some(length @ 0..=16usize) => Ts::Tuple(vec![element; length]),
                    _ => Ts::Array(Box::new(element)),
                });
            }
            syn::Type::Tuple(tuple) if tuple.elems.is_empty() => return Ok(Ts::text("null")),
            syn::Type::Tuple(tuple) => {
                let parts = tuple.elems.iter().map(|part| self.ty(scope, part, way));
                return Ok(Ts::Tuple(parts.collect::<Result<_, _>>()?));
            }
            syn::Type::Path(path) if path.qself.is_none() => &path.path,
            _ => return Err(unknown(format!("Rexc knows no JSON for `{quoted}`"))),
        };
        let last = path.segments.last().expect("a path has a segment");
        let arguments: Vec<&syn::Type> = match &last.arguments {
            syn::PathArguments::AngleBracketed(arguments) => arguments
                .args
                .iter()
                .filter_map(|argument| match argument {
                    syn::GenericArgument::Type(ty) => Some(ty),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let name = last.ident.to_string();
        match scope.find(self.projects, path)? {
            Found::Parameter => return Ok(Ts::Text(name)),
            Found::Type(owner, decl) => {
                self.pending.push((owner, decl));
                let expected = decl.item.generics.type_params().count();
                if arguments.len() != expected {
                    return Err(Diagnostic::new(
                        codes::JSON_SHAPE,
                        ty.span(),
                        format!("`{name}` has {expected} type parameters and `{quoted}` gives {}", arguments.len()),
                    )
                    .help("write every type argument"));
                }
                let arguments = arguments.iter().map(|argument| self.ty(scope, argument, way));
                return Ok(Ts::Named(decl.name(), arguments.collect::<Result<_, _>>()?));
            }
            Found::Alias(owner, alias) => {
                if !alias.item.generics.params.is_empty() {
                    return Err(unknown(format!("`{name}` is an alias with parameters, which Rexc does not follow")));
                }
                let scope = Scope { owner, module: &alias.module, imports: &alias.imports, parameters: &[] };
                return self.ty(&scope, &alias.item.ty, way);
            }
            Found::Renamed(path) => {
                return self.ty(scope, &syn::Type::Path(syn::TypePath { attrs: Vec::new(), qself: None, path }), way)
            }
            Found::Elsewhere => {}
        }
        let mut argument = |index: usize| match arguments.get(index) {
            Some(argument) => self.ty(scope, argument, way),
            None => Err(unknown(format!("`{quoted}` needs its type arguments"))),
        };
        Ok(match name.as_str() {
            "bool" | "AtomicBool" => Ts::text("boolean"),
            "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize"
            | "f32" | "f64" | "NonZeroU8" | "NonZeroU16" | "NonZeroU32" | "NonZeroU64" | "NonZeroU128"
            | "NonZeroUsize" | "NonZeroI8" | "NonZeroI16" | "NonZeroI32" | "NonZeroI64" | "NonZeroI128"
            | "NonZeroIsize" | "AtomicU8" | "AtomicU16" | "AtomicU32" | "AtomicU64" | "AtomicUsize" | "AtomicI8"
            | "AtomicI16" | "AtomicI32" | "AtomicI64" | "AtomicIsize" => Ts::text("number"),
            "String" | "str" | "char" | "Path" | "PathBuf" | "CString" | "IpAddr" | "Ipv4Addr" | "Ipv6Addr"
            | "SocketAddr" | "SocketAddrV4" | "SocketAddrV6" => Ts::text("string"),
            "PhantomData" => Ts::text("null"),
            "Option" => argument(0)?.or_null(),
            "Result" => {
                let case = |name: &str, ty: Ts| {
                    let property = Property { name: name.to_string(), optional: false, ty, doc: None };
                    (None, Ts::Object(vec![property]))
                };
                Ts::Or(vec![case("Ok", argument(0)?), case("Err", argument(1)?)])
            }
            "Box" | "Rc" | "Arc" | "Cow" | "Cell" | "RefCell" | "Mutex" | "RwLock" | "Wrapping" | "Saturating"
            | "Reverse" => argument(0)?,
            "Vec" | "VecDeque" | "LinkedList" | "BinaryHeap" | "HashSet" | "BTreeSet" | "IndexSet" => {
                Ts::Array(Box::new(argument(0)?))
            }
            "Map" if arguments.is_empty() => Ts::Map(Box::new(Ts::text("string")), Box::new(Ts::text(JSON_VALUE))),
            "HashMap" | "BTreeMap" | "IndexMap" | "Map" => {
                let key = match argument(0)? {
                    Ts::Text(key) if key == "boolean" => {
                        Ts::Or(vec![(None, Ts::string("true")), (None, Ts::string("false"))])
                    }
                    key @ (Ts::Text(_) | Ts::Named(..)) => key,
                    _ => return Err(unknown(format!("the keys of `{quoted}` are not strings in JSON"))),
                };
                Ts::Map(Box::new(key), Box::new(argument(1)?))
            }
            "Value" if scope.root(path).as_deref() == Some("serde_json") => Ts::text(JSON_VALUE),
            _ => {
                let mut error = unknown(format!("Rexc knows no JSON for `{quoted}`"));
                error.help = Some(format!(
                    "derive `rexc::Json` where `{name}` is declared, in this crate or one it depends on by path (written \
                     out, and not by a macro), or say whose JSON it has: `#[rexc(json = \"String\")]`"
                ));
                return Err(error);
            }
        })
    }
}
