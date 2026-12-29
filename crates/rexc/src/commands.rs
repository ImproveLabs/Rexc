//! What `#[rexc::commands]` writes its `call` with: arguments read by name from a JSON object, and answers as JSON.

pub use serde_json::Value;

/// The arguments of one call.
pub struct Arguments {
    command: &'static str,
    values: serde_json::Map<String, Value>,
}

impl Arguments {
    /// `arguments` is an object with each by its name, or `null` for none.
    pub fn new(command: &'static str, arguments: Value) -> Result<Arguments, Value> {
        let values = match arguments {
            Value::Object(values) => values,
            Value::Null => serde_json::Map::new(),
            _ => return Err(Value::String(format!("{command}: the arguments are not an object"))),
        };
        Ok(Arguments { command, values })
    }

    /// Takes the argument `name`. One that is left out reads as `null`, so an `Option` may be.
    pub fn take<T: serde::de::DeserializeOwned>(&mut self, name: &str) -> Result<T, Value> {
        let value = self.values.remove(name);
        let missing = value.is_none();
        serde_json::from_value(value.unwrap_or_default()).map_err(|error| {
            let problem = if missing { "is missing".to_string() } else { format!("is wrong: {error}") };
            Value::String(format!("{}: `{name}` {problem}", self.command))
        })
    }
}

/// An answer, or the error that rejects a call, as JSON.
pub fn value(command: &str, value: impl serde::Serialize) -> Result<Value, Value> {
    serde_json::to_value(value)
        .map_err(|error| Value::String(format!("{command}: its answer can't be written as JSON: {error}")))
}

/// What a call of a command that does not exist is rejected with.
pub fn unknown(commands: &str, command: &str) -> Value {
    Value::String(format!("{commands} has no command `{command}`"))
}
