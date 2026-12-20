/// A type, the same for both platforms: what a manifest names and what a declaration resolves to.
#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    String,
    /// Swift `Data`, Kotlin `ByteArray`: an i32 count and the raw bytes.
    Bytes,
    Url,
    Date,
    Unit,
    Optional(Box<Ty>),
    /// An array, list or set (`set`: a Swift `Set`, for TypeScript).
    List(Box<Ty>),
    /// A map with String keys.
    Map(Box<Ty>),
    /// Three-state optional distinguishing `undefined` from `null`.
    JsOption(Box<Ty>),
    /// An insertion-ordered map with String keys.
    OrderedMap(Box<Ty>),
    /// An arbitrary JSON value preserving `undefined` vs `null` and key order.
    JsonValue,
    Record(String),
    Enum(String),
    Union(String),
    /// A Rexc buffer: memory both sides share.
    Buffer,
    /// A platform object: Kotlin's `SharedRef<T>`, Swift's `SharedRef<PointerType>`, by the carried class's name.
    SharedRef(String),
    /// Android's `dev.improve.rexc.ActivityId`.
    Activity,
    /// A closure parameter.
    Function {
        parameters: Vec<Ty>,
        result: Box<Ty>,
        is_async: bool,
    },
}

impl Ty {
    pub fn is_scalar(&self) -> bool {
        matches!(
            self,
            Ty::Bool | Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::F32 | Ty::F64
        )
    }
}
