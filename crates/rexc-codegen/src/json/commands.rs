//! `commands.gen.ts`: for each impl with `#[rexc::commands]` an interface of its functions, and the function that makes
//! a client of whatever carries the calls.

use super::names::Scope;
use super::typescript::{Printer, Ts, JSON_VALUE};
use super::{Reader, Way};
use crate::coded;
use crate::project::Project;
use crate::typescript::{doc, literal, property};
use rexc_decl::{codes, CommandsDecl};
use std::collections::BTreeMap;

pub(super) struct Client<'a> {
    /// As Rust spells it.
    krate: &'a str,
    decl: &'a CommandsDecl,
    commands: Vec<Signature>,
}

struct Signature {
    parameters: Vec<Ts>,
    result: Option<Ts>,
}

impl Client<'_> {
    pub fn types(&self) -> impl Iterator<Item = &Ts> {
        self.commands.iter().flat_map(|command| command.parameters.iter().chain(&command.result))
    }
}

/// The clients of `declared`, commands of `project`, whose types join those that `reader` has yet to describe.
pub(super) fn read<'a>(
    project: &'a Project,
    declared: Vec<&'a CommandsDecl>,
    reader: &mut Reader<'a>,
) -> Result<Vec<Client<'a>>, String> {
    let mut clients: BTreeMap<String, Client> = BTreeMap::new();
    for decl in declared {
        let name = decl.name.to_string();
        let scope = Scope { owner: project, module: &decl.module, imports: &decl.imports, parameters: &[] };
        let mut commands = Vec::new();
        for command in &decl.commands {
            let mut read = |ty: &syn::Type, way| {
                reader.ty(&scope, ty, way).map_err(|mut error| {
                    // The help for a field has no place on a parameter.
                    if error.help.as_deref().is_some_and(|help| help.contains("on the field")) {
                        error.help = Some("take or answer a type with `rexc::Json` in its place".into());
                    }
                    error.within(format!("{name}::{}", command.name)).in_file(&decl.file)
                })
            };
            let parameters = command.parameters.iter().map(|it| read(&it.ty, Way::In)).collect::<Result<_, _>>()?;
            let result = command.result.as_ref().map(|ty| read(ty, Way::Out)).transpose()?;
            commands.push(Signature { parameters, result });
        }
        if let Some(other) = clients.insert(name.clone(), Client { krate: &project.name, decl, commands }) {
            return Err(coded(
                codes::DUPLICATE_TYPE,
                &name,
                format!("{} and {} both declare commands of a `{name}`", other.decl.file, decl.file),
                "rename one, or write its commands in one impl",
            ));
        }
    }
    Ok(clients.into_values().collect())
}

pub(super) fn file(
    clients: &[Client],
    header: &str,
    import: Option<&str>,
    written: &Printer,
    accepted: &Printer,
) -> String {
    let mut body = String::new();
    for Client { krate, decl, commands } in clients {
        let name = &decl.name;
        body.push('\n');
        body.push_str(&doc("", decl.docs.as_deref(), &[]));
        body.push_str(&format!("export interface {name} {{\n"));
        let mut calls = String::new();
        for (command, signature) in decl.commands.iter().zip(commands) {
            let (key, name) = (property(&command.js_name), literal(&command.js_name));
            let parameters: Vec<_> = command
                .parameters
                .iter()
                .zip(&signature.parameters)
                .map(|(parameter, ty)| format!("{}: {}", parameter.js_name, accepted.ty(ty, "  ")))
                .collect();
            let result = signature.result.as_ref().map_or("void".to_string(), |ty| written.ty(ty, "  "));
            body.push_str(&doc("  ", command.docs.as_deref(), &[]));
            body.push_str(&format!("  {key}: ({}) => Promise<{result}>;\n", parameters.join(", ")));
            let names: Vec<_> = command.parameters.iter().map(|parameter| parameter.js_name.as_str()).collect();
            let names = names.join(", ");
            let object = if names.is_empty() { "{}".to_string() } else { format!("{{ {names} }}") };
            calls.push_str(&format!("    {key}: ({names}) => $run({name}, {object}),\n"));
        }
        body.push_str("}\n");
        body.push_str(&format!(
            "\n/** `{name}` over `call`, which has Rust run a command and rejects with what it answers as an error. */\n\
             export function create{name}(call: RexcCall): {name} {{\n\
             \x20 const $run = <T>(command: string, args: {{ [name: string]: unknown }}) => call(command, args) as Promise<T>;\n\
             \x20 return {{\n{calls}  }};\n}}\n"
        ));
        if let Some(entry) = &decl.entry {
            let entry = literal(&format!("{}{entry}", decl.module));
            let krate = literal(krate);
            body.push_str(&format!(
                "\n/** The `#[test]` that serves `{name}`, by its path in the crate. */\nexport const serves{name} = {entry};\n\
                 \n/** What starts `{name}` for a test. */\n\
                 export const {name} = {{ crate: {krate}, serves: serves{name}, create: create{name} }};\n"
            ));
        }
    }
    // No Rust name has a `$`, so no parameter hides `$run`.
    let import = import
        .filter(|_| clients.iter().flat_map(Client::types).any(|ty| ty.mentions(JSON_VALUE) || !ty.names().is_empty()))
        .map_or(String::new(), |file| format!("import type * as Json from {};\n\n", literal(file)));
    format!(
        "// {header}\n{import}/** Carries a command and its arguments to Rust's `call`, and its answer back. */\n\
         export type RexcCall = (command: string, args: {{ [name: string]: unknown }}) => Promise<unknown>;\n{body}"
    )
}
