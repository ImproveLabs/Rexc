use std::collections::BTreeMap;

use crate::{Diagnostic, ErrorCodesDecl, ModuleDecl, RustModuleDecl, RustType, UnionTag};

/// A direct Rust import from an external crate, by the imported type name.
pub type TypeImports = BTreeMap<String, String>;

/// What Rust source declares: its types, their doc comments, and its modules.
#[derive(Clone, Default)]
pub struct Declarations {
    pub types: Vec<RustType>,
    /// Doc comments by [`docs_of`](crate::docs_of)'s keys.
    pub docs: BTreeMap<String, String>,
    pub modules: Vec<ModuleDecl>,
    pub constants: Vec<crate::Constant>,
    /// The types of constants, by name: those with a Rexc derive.
    pub constant_types: BTreeMap<String, crate::ConstantType>,
    /// What each module imports, by its path as [`Constant::module`](crate::Constant::module) is written.
    pub constant_imports: BTreeMap<String, crate::ConstantImports>,
    /// The structs of `rexc_buffer::layout!`, with or without a generated view.
    pub layouts: Vec<crate::LayoutDecl>,
    /// The types with `#[derive(rexc::Json)]`.
    pub json_types: Vec<crate::JsonDecl>,
    /// Every `type` item, for the types that name one.
    pub aliases: Vec<crate::AliasDecl>,
    /// What each module's `use` items name.
    pub uses: Vec<crate::UseDecl>,
    /// The impls with `#[rexc::commands]`.
    pub commands: Vec<crate::CommandsDecl>,
    pub record_fields: BTreeMap<String, Vec<syn::Field>>,
    pub union_fields: BTreeMap<String, Vec<syn::Field>>,
    pub rust_objects: Vec<RustModuleDecl>,
    pub rust_listeners: Vec<crate::ListenerDecl>,
    pub rust_modules: Vec<RustModuleDecl>,
    pub rust_module_imports: BTreeMap<String, TypeImports>,
    pub union_tags: BTreeMap<String, UnionTag>,
    pub error_codes: Vec<ErrorCodesDecl>,
    pub type_imports: BTreeMap<String, TypeImports>,
    pub module_imports: BTreeMap<String, TypeImports>,
    /// Types under a cfg gate, which are errors only when a member reaches them.
    pub conditional_types: BTreeMap<String, ConditionalType>,
    /// `#[rexc::service]` traits.
    pub services: Vec<crate::linked::ServiceDecl>,
    /// `#[rexc::provide]` impls.
    pub providers: Vec<crate::linked::ProviderDecl>,
    /// `#[rexc::start]` functions, in the order of the source.
    pub starts: Vec<crate::linked::StartDecl>,
}

#[derive(Clone)]
pub struct ConditionalType {
    pub diagnostic: Diagnostic,
    pub file: Option<String>,
}

impl Declarations {
    /// Adds another file's declarations.
    pub fn extend(&mut self, other: Declarations) {
        self.types.extend(other.types);
        self.docs.extend(other.docs);
        self.modules.extend(other.modules);
        self.constants.extend(other.constants);
        self.constant_types.extend(other.constant_types);
        self.constant_imports.extend(other.constant_imports);
        self.layouts.extend(other.layouts);
        self.json_types.extend(other.json_types);
        self.aliases.extend(other.aliases);
        self.uses.extend(other.uses);
        self.commands.extend(other.commands);
        self.record_fields.extend(other.record_fields);
        self.union_fields.extend(other.union_fields);
        self.rust_objects.extend(other.rust_objects);
        self.rust_listeners.extend(other.rust_listeners);
        self.rust_modules.extend(other.rust_modules);
        self.rust_module_imports.extend(other.rust_module_imports);
        self.union_tags.extend(other.union_tags);
        self.error_codes.extend(other.error_codes);
        self.type_imports.extend(other.type_imports);
        self.module_imports.extend(other.module_imports);
        self.conditional_types.extend(other.conditional_types);
        self.services.extend(other.services);
        self.providers.extend(other.providers);
        self.starts.extend(other.starts);
    }

    /// The declared type named `name`.
    pub fn find(&self, name: &str) -> Option<&RustType> {
        self.types.iter().find(|t| t.name() == name)
    }
}
