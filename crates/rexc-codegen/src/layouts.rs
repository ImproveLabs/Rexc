//! The Kotlin and Swift views of a crate's `rexc_buffer::layout!` declarations. They are read from source into the
//! descriptors the macro would compile, which `rexc_buffer::codegen` writes: nothing is compiled, and there is one
//! writer of views.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rexc_buffer::layout::{align_up, max_align, problem};
use rexc_buffer::{codegen, FieldDesc, Kind, LayoutDesc};
use rexc_decl::{codes, ConstantLanguage as Language, Diagnostic, LayoutDecl};
use syn::spanned::Spanned;

use crate::coded;
use crate::constants::length;
use crate::project::Project;

/// A layout's descriptor and the crate that declares it.
#[derive(Clone, Copy)]
struct Read<'a> {
    owner: &'a Project,
    desc: &'static LayoutDesc,
}

#[derive(Default)]
struct Reader<'a> {
    /// By the declaring crate's directory, the module and the name.
    read: BTreeMap<(&'a Path, &'a str, String), Read<'a>>,
    active: BTreeSet<(&'a Path, &'a str, String)>,
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

fn failed(layout: &LayoutDecl, span: proc_macro2::Span, message: impl Into<String>, help: &str) -> String {
    Diagnostic::new(codes::LAYOUT, span, message)
        .within(format!("{}{}", layout.module, layout.name))
        .help(help)
        .in_file(&layout.file)
}

fn package(project: &Project) -> &str {
    project.kotlin_package.as_deref().filter(|package| !package.is_empty()).unwrap_or(&project.name)
}

impl<'a> Reader<'a> {
    /// The layout `owner` declares, as the macro describes it. The generator is one short run, so what it reads stays
    /// for the rest of the process, as a compiled descriptor does.
    fn layout(&mut self, owner: &'a Project, layout: &'a LayoutDecl) -> Result<&'static LayoutDesc, String> {
        let key = (owner.root.as_path(), layout.module.as_str(), layout.name.to_string());
        if let Some(read) = self.read.get(&key) {
            return Ok(read.desc);
        }
        if !self.active.insert(key.clone()) {
            return Err(failed(layout, layout.name.span(), "the layout contains itself", "nest another layout"));
        }
        let mut fields = Vec::new();
        let mut end = 0;
        for field in &layout.fields {
            let kind = self.kind(owner, layout, &field.ty)?;
            let offset = match (layout.size, field.offset) {
                (Some(_), Some(offset)) => offset,
                (None, None) => align_up(end, kind.align()),
                _ => {
                    return Err(failed(
                        layout,
                        field.name.span(),
                        "a layout gives its size and every offset, or none of them",
                        "write `= <bytes>` after the layout and each field, or after neither",
                    ))
                }
            };
            end = offset + kind.size();
            fields.push(FieldDesc {
                name: leak(&field.name.to_string()),
                kind,
                offset,
                out: field.out,
                sync: field.sync,
                doc: leak(&field.doc),
            });
        }
        let fields: &'static [FieldDesc] = fields.leak();
        let align = max_align(fields);
        let desc: &'static LayoutDesc = Box::leak(Box::new(LayoutDesc {
            name: leak(&layout.name.to_string()),
            view: leak(&layout.view),
            size: layout.size.unwrap_or_else(|| align_up(end, align)),
            align,
            fields,
            doc: leak(&layout.doc),
            open: layout.open,
        }));
        if let Some(problem) = problem(desc) {
            return Err(failed(
                layout,
                layout.name.span(),
                problem,
                "correct the layout, which does not compile either",
            ));
        }
        self.active.remove(&key);
        self.read.insert(key, Read { owner, desc });
        Ok(desc)
    }

    fn kind(&mut self, owner: &'a Project, layout: &LayoutDecl, ty: &syn::Type) -> Result<Kind, String> {
        match ty {
            syn::Type::Paren(inner) => self.kind(owner, layout, &inner.elem),
            syn::Type::Group(inner) => self.kind(owner, layout, &inner.elem),
            syn::Type::Array(array) => {
                let element = self.kind(owner, layout, &array.elem)?;
                if matches!(element, Kind::Array(..)) {
                    let help = "nest a layout that holds the inner array";
                    return Err(failed(layout, ty.span(), "a view has no arrays of arrays", help));
                }
                let count = length(&owner.declarations, &array.len, &layout.module)
                    .map_err(|error| error.within(layout.name.to_string()).in_file(&layout.file))?;
                Ok(Kind::Array(Box::leak(Box::new(element)), count))
            }
            syn::Type::Path(path) if path.qself.is_none() => {
                let name = path.path.segments.last().unwrap().ident.to_string();
                Ok(match name.as_str() {
                    "u8" => Kind::U8,
                    "i8" => Kind::I8,
                    "u16" => Kind::U16,
                    "i16" => Kind::I16,
                    "u32" => Kind::U32,
                    "i32" => Kind::I32,
                    "u64" => Kind::U64,
                    "i64" => Kind::I64,
                    "f32" => Kind::F32,
                    "f64" => Kind::F64,
                    "bool" => Kind::Bool,
                    "Bool32" => Kind::Bool32,
                    _ => Kind::Layout(self.nested(owner, layout, &name, ty.span())?),
                })
            }
            _ => Err(failed(
                layout,
                ty.span(),
                "a field is a number, a bool, a layout or an array of one",
                "change the type",
            )),
        }
    }

    /// The layout named `name`: one of the same module, then of the same crate, then of a crate it depends on.
    fn nested(
        &mut self,
        owner: &'a Project,
        layout: &LayoutDecl,
        name: &str,
        span: proc_macro2::Span,
    ) -> Result<&'static LayoutDesc, String> {
        let named = |project: &'a Project| {
            project.declarations.layouts.iter().filter(move |it| it.name == name).map(move |it| (project, it))
        };
        let own: Vec<_> = named(owner).collect();
        let beside = own.iter().copied().find(|(_, it)| it.module == layout.module && it.file == layout.file);
        let mut found = beside.map_or(own, |it| vec![it]);
        if found.is_empty() {
            found = owner.dependencies.iter().flat_map(|dependency| named(&**dependency)).collect();
        }
        match found.as_slice() {
            [(owner, declared)] => self.layout(owner, declared),
            [] => Err(failed(
                layout,
                span,
                format!("no layout `{name}` in this crate, nor in one it depends on that generates views"),
                "a nested layout's crate generates its view: mark it there with #[rexc_buffer(kotlin)] or (swift)",
            )),
            _ => Err(failed(layout, span, format!("several layouts are named `{name}`"), "rename one of them")),
        }
    }

    /// The layouts `project` marks for `language`.
    fn roots(&mut self, project: &'a Project, language: Language) -> Result<Vec<&'static LayoutDesc>, String> {
        let marked = project.declarations.layouts.iter().filter(|it| it.languages.contains(&language));
        marked.map(|layout| self.layout(project, layout)).collect()
    }

    fn owner(&self, desc: &'static LayoutDesc) -> &'a Project {
        self.read.values().find(|read| std::ptr::eq(read.desc, desc)).expect("a layout is read before it is used").owner
    }
}

/// The view files of `project`: its marked layouts and those they nest. A nested layout of another crate is that
/// crate's to generate, since two files with one class would not compile together.
pub(crate) fn files(project: &Project, header: &str) -> Result<BTreeMap<String, String>, String> {
    let mut reader = Reader::default();
    let mut out = BTreeMap::new();
    let file = format!("{}Layouts", rexc_decl::names::upper_camel(&project.name));
    for language in [Language::Kotlin, Language::Swift] {
        let roots = reader.roots(project, language)?;
        if roots.is_empty() {
            continue;
        }
        let mut reached: Vec<&'static LayoutDesc> = Vec::new();
        for desc in roots.iter().flat_map(|root| root.nested().into_iter().chain([*root])) {
            if !reached.iter().any(|it| std::ptr::eq(*it, desc)) {
                reached.push(desc);
            }
        }
        let (mut own, mut imports) = (BTreeMap::new(), BTreeSet::new());
        for desc in reached {
            let reserved = if language == Language::Kotlin { codegen::KOTLIN_MEMBERS } else { codegen::SWIFT_MEMBERS };
            if let Some(field) = desc.fields.iter().find(|field| reserved.contains(&field.name)) {
                return Err(coded(
                    codes::LAYOUT,
                    &format!("{}.{}", desc.name, field.name),
                    "the field would hide a member every generated view has",
                    "rename the field",
                ));
            }
            let owner = reader.owner(desc);
            if owner.root == project.root {
                if own.insert(desc.view, desc).is_some() {
                    return Err(coded(
                        codes::OUTPUT_COLLISION,
                        desc.view,
                        "two layouts with a generated view share this view name",
                        "rename one view",
                    ));
                }
                continue;
            }
            let theirs = reader.roots(owner, language)?;
            let generated = |root: &&'static LayoutDesc| {
                std::ptr::eq(*root, desc) || root.nested().iter().any(|it| std::ptr::eq(*it, desc))
            };
            if !theirs.iter().any(generated) {
                return Err(coded(
                    codes::LAYOUT,
                    &format!("{}::{}", owner.name, desc.name),
                    format!("`{}` nests this layout, whose crate generates no {language:?} view of it", project.name),
                    format!("mark it there with #[rexc_buffer({})]", format!("{language:?}").to_lowercase()),
                ));
            }
            if language == Language::Kotlin && package(owner) != package(project) {
                imports.insert(format!("{}.{}", package(owner), desc.view));
            }
        }
        let write = |desc: &LayoutDesc| own.contains_key(desc.view);
        let (path, text) = if language == Language::Kotlin {
            let package = package(project);
            let imports: Vec<_> = imports.into_iter().collect();
            (
                format!("kotlin/{}/{file}.kt", package.replace('.', "/")),
                codegen::kotlin_file(header, package, &imports, &roots, &write),
            )
        } else {
            (format!("swift/{file}.swift"), codegen::swift_file(header, &roots, &write))
        };
        out.insert(path, text);
    }
    Ok(out)
}
