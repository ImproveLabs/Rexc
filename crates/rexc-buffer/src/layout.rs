//! Layouts: fixed-size, little-endian records at explicit offsets, declared once in Rust with
//! [`layout!`](crate::layout), checked at compile time, and described at run time by a
//! [`LayoutDesc`] from which Rexc generates the Kotlin and Swift views ([`crate::codegen`]).

use std::fmt::Write as _;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering};

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F32,
    F64,
    /// One byte, 0 or 1 (any non-zero byte reads as `true`).
    Bool,
    /// Four bytes, little-endian, 0 or 1 (any non-zero word reads as `true`).
    Bool32,
    /// A nested layout, stored inline.
    Layout(&'static LayoutDesc),
    /// `count` elements of a kind, back to back.
    Array(&'static Kind, usize),
}

impl Kind {
    pub const fn size(&self) -> usize {
        match self {
            Kind::U8 | Kind::I8 | Kind::Bool => 1,
            Kind::U16 | Kind::I16 => 2,
            Kind::U32 | Kind::I32 | Kind::F32 | Kind::Bool32 => 4,
            Kind::U64 | Kind::I64 | Kind::F64 => 8,
            Kind::Layout(desc) => desc.size,
            Kind::Array(element, count) => element.size() * *count,
        }
    }

    pub const fn align(&self) -> usize {
        match self {
            Kind::Layout(desc) => desc.align,
            Kind::Array(element, _) => element.align(),
            _ => self.size(),
        }
    }

    /// Writes the spelling in a layout's canonical text without allocating.
    pub fn write_spelling(&self, out: &mut impl std::fmt::Write) -> std::fmt::Result {
        match self {
            Kind::U8 => out.write_str("u8"),
            Kind::I8 => out.write_str("i8"),
            Kind::U16 => out.write_str("u16"),
            Kind::I16 => out.write_str("i16"),
            Kind::U32 => out.write_str("u32"),
            Kind::I32 => out.write_str("i32"),
            Kind::U64 => out.write_str("u64"),
            Kind::I64 => out.write_str("i64"),
            Kind::F32 => out.write_str("f32"),
            Kind::F64 => out.write_str("f64"),
            Kind::Bool => out.write_str("bool"),
            Kind::Bool32 => out.write_str("bool32"),
            Kind::Layout(desc) => out.write_str(desc.name),
            Kind::Array(element, count) => {
                out.write_str("[")?;
                element.write_spelling(out)?;
                write!(out, ";{count}]")
            }
        }
    }

    /// The spelling in a layout's canonical text: `u32`, `Pose`, `[u8;168]`.
    pub fn spelling(&self) -> String {
        let mut out = String::new();
        let _ = self.write_spelling(&mut out);
        out
    }

    /// Whether the kind is one atomic word: what `sync` (Acquire/Release) accepts.
    pub const fn is_sync_word(&self) -> bool {
        matches!(self, Kind::U32 | Kind::I32 | Kind::U64 | Kind::I64)
    }
}

/// One field of a layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDesc {
    pub name: &'static str,
    pub kind: Kind,
    pub offset: usize,
    /// Only Rust writes it: the generated Kotlin and Swift views have no setter.
    pub out: bool,
    /// A sequence word: the views also get Acquire loads and Release stores for it.
    pub sync: bool,
    pub doc: &'static str,
}

/// A layout as the program sees it at run time.
#[derive(Debug, PartialEq, Eq)]
pub struct LayoutDesc {
    pub name: &'static str,
    /// The view type's name, which the Kotlin and Swift views take too.
    pub view: &'static str,
    pub size: usize,
    pub align: usize,
    pub fields: &'static [FieldDesc],
    pub doc: &'static str,
    /// Whether the generated Kotlin view class is `open` (subclassable).
    pub open: bool,
}

/// The layout a field nests, looking through arrays.
fn nested_layout(kind: &Kind) -> Option<&'static LayoutDesc> {
    match kind {
        Kind::Layout(desc) => Some(desc),
        Kind::Array(element, _) => nested_layout(element),
        _ => None,
    }
}

impl LayoutDesc {
    /// The canonical text both sides record in a buffer and compare: this layout, then every
    /// layout nested in it (once each), joined by `+`.
    ///
    /// `Wrist(544/8){op:i32@0,time:u64@8,window:Pose@16}+Pose(28/4){tx:f32@0,...}`
    pub fn canonical(&'static self) -> String {
        let mut out = String::new();
        for (index, desc) in [self].into_iter().chain(self.nested()).enumerate() {
            if index > 0 {
                out.push('+');
            }
            let _ = write!(out, "{}({}/{}){{", desc.name, desc.size, desc.align);
            for (i, field) in desc.fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}:", field.name);
                let _ = field.kind.write_spelling(&mut out);
                let _ = write!(out, "@{}", field.offset);
            }
            out.push('}');
        }
        out
    }

    /// The layouts nested in this one, once each, innermost first (not this one).
    pub fn nested(&'static self) -> Vec<&'static LayoutDesc> {
        let mut out: Vec<&'static LayoutDesc> = Vec::new();
        for field in self.fields {
            if let Some(nested) = nested_layout(&field.kind) {
                for desc in nested.nested().into_iter().chain([nested]) {
                    if desc.name != self.name && !out.iter().any(|it| it.name == desc.name) {
                        out.push(desc);
                    }
                }
            }
        }
        out
    }
}

/// The widest alignment among `fields` (1 for none): a layout's alignment.
pub const fn max_align(fields: &[FieldDesc]) -> usize {
    let mut align = 1;
    let mut i = 0;
    while i < fields.len() {
        let a = fields[i].kind.align();
        if a > align {
            align = a;
        }
        i += 1;
    }
    align
}

/// Rounds `offset` up to the next multiple of `align` (must be `>= 1`).
pub const fn align_up(offset: usize, align: usize) -> usize {
    let rem = offset % align;
    if rem == 0 { offset } else { offset + (align - rem) }
}

/// Assigns sequential `#[repr(C)]` byte offsets to `fields`, ignoring their initial `offset` values.
pub const fn repr_c_fields<const N: usize>(mut fields: [FieldDesc; N]) -> [FieldDesc; N] {
    let mut cursor = 0;
    let mut i = 0;
    while i < N {
        let align = fields[i].kind.align();
        let size = fields[i].kind.size();
        let offset = align_up(cursor, align);
        fields[i].offset = offset;
        cursor = offset + size;
        i += 1;
    }
    fields
}

/// The `#[repr(C)]` total byte size for `fields`: end of the last field rounded up to [`max_align`].
/// Empty layouts have size 0 (and alignment 1).
pub const fn repr_c_size(fields: &[FieldDesc]) -> usize {
    let mut end = 0;
    let mut i = 0;
    while i < fields.len() {
        let field_end = fields[i].offset + fields[i].kind.size();
        if field_end > end {
            end = field_end;
        }
        i += 1;
    }
    align_up(end, max_align(fields))
}

const fn str_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The byte offset of the field named `name` in `desc`, or `None` if no such field exists.
pub const fn field_offset(desc: &LayoutDesc, name: &str) -> Option<usize> {
    let mut i = 0;
    while i < desc.fields.len() {
        if str_eq(desc.fields[i].name, name) {
            return Some(desc.fields[i].offset);
        }
        i += 1;
    }
    None
}

/// Like [`field_offset`], panicking at compile time if `name` is not a field of `desc`.
pub const fn expect_field_offset(desc: &LayoutDesc, name: &str) -> usize {
    match field_offset(desc, name) {
        Some(offset) => offset,
        None => panic!("rexc_buffer::layout!: unknown field"),
    }
}

/// Compile-time checks of a declared layout; [`layout!`](crate::layout) evaluates this in a
/// `const`, so a bad declaration fails to build.
pub const fn validate(desc: &LayoutDesc) {
    if let Some(problem) = problem(desc) {
        panic!("{}", problem);
    }
}

/// What is wrong with a layout, for [`validate`] and for the generator, which reads layouts from source.
pub const fn problem(desc: &LayoutDesc) -> Option<&'static str> {
    let fields = desc.fields;
    let mut i = 0;
    while i < fields.len() {
        let field = &fields[i];
        let size = field.kind.size();
        if field.offset % field.kind.align() != 0 {
            return Some("rexc_buffer::layout!: a field is not aligned to its own width");
        }
        if field.offset + size > desc.size {
            return Some("rexc_buffer::layout!: a field ends past the layout's size");
        }
        if field.sync && !field.kind.is_sync_word() {
            return Some("rexc_buffer::layout!: only a u32, i32, u64 or i64 field can be sync");
        }
        let mut j = i + 1;
        while j < fields.len() {
            let other = &fields[j];
            let other_end = other.offset + other.kind.size();
            if field.offset < other_end && other.offset < field.offset + size {
                return Some("rexc_buffer::layout!: two fields overlap");
            }
            j += 1;
        }
        i += 1;
    }
    None
}

/// A type a layout field can have: a scalar, a layout, or a fixed array of either.
///
/// # Safety
/// `KIND` must describe exactly the bytes [`Field::make`]'s result reads and writes.
pub unsafe trait Field {
    const KIND: Kind;
    /// What a view hands out for the field: a [`Scalar`], a nested view, or an [`Array`].
    type Ref<'a>;
    /// # Safety
    /// `ptr` is aligned for `KIND`, and `KIND.size()` bytes there stay valid for `'a` under the
    /// region contract (crate docs).
    unsafe fn make<'a>(ptr: *mut u8) -> Self::Ref<'a>;
}

/// A declared layout (implemented by [`layout!`](crate::layout)).
///
/// # Safety
/// `DESC` must match the generated accessors.
pub unsafe trait Layout: Field {
    const DESC: &'static LayoutDesc;
}

/// A scalar that can be loaded and stored as one atomic access of its own width.
pub trait Atom: Copy {
    /// # Safety
    /// `ptr` is aligned and valid for the width.
    unsafe fn load(ptr: *mut u8, order: Ordering) -> Self;
    /// # Safety
    /// As [`Atom::load`].
    unsafe fn store(ptr: *mut u8, value: Self, order: Ordering);
}

macro_rules! atom {
    ($t:ty, $atomic:ty, $to:expr, $from:expr, $kind:ident) => {
        impl Atom for $t {
            #[inline(always)]
            unsafe fn load(ptr: *mut u8, order: Ordering) -> Self {
                let bits = <$atomic>::from_ptr(ptr.cast()).load(order);
                #[allow(clippy::redundant_closure_call)]
                ($from)(bits)
            }
            #[inline(always)]
            unsafe fn store(ptr: *mut u8, value: Self, order: Ordering) {
                #[allow(clippy::redundant_closure_call)]
                <$atomic>::from_ptr(ptr.cast()).store(($to)(value), order)
            }
        }

        unsafe impl Field for $t {
            const KIND: Kind = Kind::$kind;
            type Ref<'a> = Scalar<'a, $t>;
            #[inline(always)]
            unsafe fn make<'a>(ptr: *mut u8) -> Scalar<'a, $t> {
                Scalar { ptr, _region: PhantomData }
            }
        }
    };
}

atom!(u8, AtomicU8, |v: u8| v, |b: u8| b, U8);
atom!(i8, AtomicU8, |v: i8| v as u8, |b: u8| b as i8, I8);
atom!(u16, AtomicU16, |v: u16| v, |b: u16| b, U16);
atom!(i16, AtomicU16, |v: i16| v as u16, |b: u16| b as i16, I16);
atom!(u32, AtomicU32, |v: u32| v, |b: u32| b, U32);
atom!(i32, AtomicU32, |v: i32| v as u32, |b: u32| b as i32, I32);
atom!(u64, AtomicU64, |v: u64| v, |b: u64| b, U64);
atom!(i64, AtomicU64, |v: i64| v as u64, |b: u64| b as i64, I64);
atom!(f32, AtomicU32, f32::to_bits, f32::from_bits, F32);
atom!(f64, AtomicU64, f64::to_bits, f64::from_bits, F64);
atom!(bool, AtomicU8, |v: bool| v as u8, |b: u8| b != 0, Bool);

/// A 4-byte little-endian boolean (0 is `false`, any non-zero value reads as `true`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bool32(pub u32);

impl Bool32 {
    pub const FALSE: Self = Self(0);
    pub const TRUE: Self = Self(1);

    #[inline(always)]
    pub const fn new(value: bool) -> Self {
        Self(value as u32)
    }

    #[inline(always)]
    pub const fn get(self) -> bool {
        self.0 != 0
    }
}

impl From<bool> for Bool32 {
    #[inline(always)]
    fn from(value: bool) -> Self {
        Self::new(value)
    }
}

impl From<Bool32> for bool {
    #[inline(always)]
    fn from(value: Bool32) -> Self {
        value.get()
    }
}

/// One 4-byte word boolean field ([`Bool32`]) of a view: reads and writes `bool` over a single
/// 4-byte atomic load/store (`0` is `false`, any non-zero value reads as `true`).
#[derive(Clone, Copy)]
pub struct WordBool<'a> {
    ptr: *mut u8,
    _region: PhantomData<&'a ()>,
}

// SAFETY: every access is atomic, and the region outlives 'a.
unsafe impl Send for WordBool<'_> {}
unsafe impl Sync for WordBool<'_> {}

impl WordBool<'_> {
    #[inline(always)]
    pub fn get(&self) -> bool {
        // SAFETY: made by a view whose binding checked alignment and bounds.
        unsafe { AtomicU32::from_ptr(self.ptr.cast()).load(Ordering::Relaxed) != 0 }
    }

    #[inline(always)]
    pub fn set(&self, value: bool) {
        // SAFETY: as in `get`.
        unsafe { AtomicU32::from_ptr(self.ptr.cast()).store(value as u32, Ordering::Relaxed) }
    }

    /// An Acquire load: reads after it see what the other side wrote before its Release store.
    #[inline(always)]
    pub fn load_acquire(&self) -> bool {
        // SAFETY: as in `get`.
        unsafe { AtomicU32::from_ptr(self.ptr.cast()).load(Ordering::Acquire) != 0 }
    }

    /// A Release store: publishes the writes made before it to an Acquire load of this field.
    #[inline(always)]
    pub fn store_release(&self, value: bool) {
        // SAFETY: as in `get`.
        unsafe { AtomicU32::from_ptr(self.ptr.cast()).store(value as u32, Ordering::Release) }
    }

    /// The field's address (for tests and debugging).
    pub fn as_ptr(&self) -> *mut u8 {
        self.ptr
    }
}

unsafe impl Field for Bool32 {
    const KIND: Kind = Kind::Bool32;
    type Ref<'a> = WordBool<'a>;
    #[inline(always)]
    unsafe fn make<'a>(ptr: *mut u8) -> WordBool<'a> {
        WordBool { ptr, _region: PhantomData }
    }
}

/// One scalar field of a view: [`get`](Scalar::get) and [`set`](Scalar::set) are each one
/// relaxed atomic access of the field's width, the same instruction as a plain access on arm64 and
/// x86_64.
#[derive(Clone, Copy)]
pub struct Scalar<'a, T> {
    ptr: *mut u8,
    _region: PhantomData<(&'a (), T)>,
}

// SAFETY: every access is atomic, and the region outlives 'a.
unsafe impl<T> Send for Scalar<'_, T> {}
unsafe impl<T> Sync for Scalar<'_, T> {}

impl<T: Atom> Scalar<'_, T> {
    #[inline(always)]
    pub fn get(&self) -> T {
        // SAFETY: made by a view whose binding checked alignment and bounds.
        unsafe { T::load(self.ptr, Ordering::Relaxed) }
    }

    #[inline(always)]
    pub fn set(&self, value: T) {
        // SAFETY: as in `get`.
        unsafe { T::store(self.ptr, value, Ordering::Relaxed) }
    }

    /// An Acquire load: reads after it see what the other side wrote before its Release store.
    #[inline(always)]
    pub fn load_acquire(&self) -> T {
        // SAFETY: as in `get`.
        unsafe { T::load(self.ptr, Ordering::Acquire) }
    }

    /// A Release store: publishes the writes made before it to an Acquire load of this field.
    #[inline(always)]
    pub fn store_release(&self, value: T) {
        // SAFETY: as in `get`.
        unsafe { T::store(self.ptr, value, Ordering::Release) }
    }

    /// The field's address (for tests and debugging).
    pub fn as_ptr(&self) -> *mut u8 {
        self.ptr
    }
}

/// A fixed array field of a view.
#[derive(Clone, Copy)]
pub struct Array<'a, T, const N: usize> {
    ptr: *mut u8,
    _region: PhantomData<(&'a (), T)>,
}

// SAFETY: as for Scalar.
unsafe impl<T, const N: usize> Send for Array<'_, T, N> {}
unsafe impl<T, const N: usize> Sync for Array<'_, T, N> {}

impl<'a, T: Field, const N: usize> Array<'a, T, N> {
    pub const fn len(&self) -> usize {
        N
    }

    pub const fn is_empty(&self) -> bool {
        N == 0
    }

    /// Element `index`, or `None` past the end.
    #[inline(always)]
    pub fn at(&self, index: usize) -> Option<T::Ref<'a>> {
        // SAFETY: in bounds; elements are back to back, each aligned like the first.
        (index < N).then(|| unsafe { self.at_unchecked(index) })
    }

    /// Element `index` without bounds checking.
    ///
    /// # Safety
    /// `index < N`.
    #[inline(always)]
    pub unsafe fn at_unchecked(&self, index: usize) -> T::Ref<'a> {
        T::make(self.ptr.add(index * T::KIND.size()))
    }

    /// An iterator over all `N` elements of the array.
    #[inline(always)]
    pub fn iter(&self) -> impl Iterator<Item = T::Ref<'a>> + '_ {
        (0..N).map(|index| unsafe { self.at_unchecked(index) })
    }
}

/// Keeps [`Kind::Array`]'s element kind in a `'static` place for each element type.
struct ElementKind<T>(PhantomData<T>);

impl<T: Field> ElementKind<T> {
    const KIND: &'static Kind = &T::KIND;
}

unsafe impl<T: Field, const N: usize> Field for [T; N] {
    const KIND: Kind = Kind::Array(ElementKind::<T>::KIND, N);
    type Ref<'a> = Array<'a, T, N>;
    #[inline(always)]
    unsafe fn make<'a>(ptr: *mut u8) -> Array<'a, T, N> {
        Array { ptr, _region: PhantomData }
    }
}

/// Declares layouts: a marker type implementing [`Layout`], a view type with one accessor per field,
/// and compile-time checks (alignment, bounds, overlap).
///
/// Layouts may specify explicit byte size and field offsets, or omit them to compute sequential
/// `#[repr(C)]` offsets and total size at compile time. Prefix a declaration with `open` (or
/// `#[rexc_buffer(open)]`) to emit `public open class` in Kotlin codegen. `#[rexc_buffer(kotlin)]`, `#[rexc_buffer(swift)]`
/// or `#[rexc_buffer(kotlin, swift)]` has `rexc generate` write the view, and those of the layouts it nests.
///
/// ```
/// rexc_buffer::layout! {
///     /// A pose: position, then rotation (automatic `#[repr(C)]` offsets).
///     pub struct Pose(PoseView) {
///         tx: f32, ty: f32, tz: f32,
///         qx: f32, qy: f32, qz: f32, qw: f32,
///     }
///
///     pub struct Wrist(WristView) = 64 {
///         /// Which operation.
///         op: i32 = 0,
///         time: u64 = 8,
///         window: Pose = 16,
///         step: i32 = 44 out,
///         seq: u32 = 48 sync,
///         spare: [u8; 12] = 52,
///     }
/// }
/// ```
#[macro_export]
macro_rules! layout {
    (@munch [] false) => {};

    (@munch [$($doc:literal)*] $open:ident #[doc = $d:literal] $($rest:tt)*) => {
        $crate::layout!(@munch [$($doc)* $d] $open $($rest)*);
    };
    (@munch [$($doc:literal)*] $open:ident #[rexc_buffer(open)] $($rest:tt)*) => {
        $crate::layout!(@munch [$($doc)*] true $($rest)*);
    };

    // For the generator, which reads the source: `rexc generate` writes the view.
    (@munch [$($doc:literal)*] $open:ident #[rexc_buffer(kotlin)] $($rest:tt)*) => {
        $crate::layout!(@munch [$($doc)*] $open $($rest)*);
    };
    (@munch [$($doc:literal)*] $open:ident #[rexc_buffer(swift)] $($rest:tt)*) => {
        $crate::layout!(@munch [$($doc)*] $open $($rest)*);
    };
    (@munch [$($doc:literal)*] $open:ident #[rexc_buffer(kotlin, swift)] $($rest:tt)*) => {
        $crate::layout!(@munch [$($doc)*] $open $($rest)*);
    };

    (@munch [$($doc:literal)*] $open:ident $vis:vis open struct $name:ident($view:ident) = $size:literal {
        $(
            $(#[doc = $fdoc:literal])*
            $field:ident : $ty:ty = $offset:literal $($flag:ident)*
        ),* $(,)?
    } $($rest:tt)*) => {
        $crate::layout!(@emit_explicit $name $view $vis true [$($doc)*] $size [
            $(($field : $ty = $offset [$($fdoc)*] [$($flag)*]))*
        ]);
        $crate::layout!(@munch [] false $($rest)*);
    };
    (@munch [$($doc:literal)*] $open:ident $vis:vis struct $name:ident($view:ident) = $size:literal {
        $(
            $(#[doc = $fdoc:literal])*
            $field:ident : $ty:ty = $offset:literal $($flag:ident)*
        ),* $(,)?
    } $($rest:tt)*) => {
        $crate::layout!(@emit_explicit $name $view $vis $open [$($doc)*] $size [
            $(($field : $ty = $offset [$($fdoc)*] [$($flag)*]))*
        ]);
        $crate::layout!(@munch [] false $($rest)*);
    };

    (@munch [$($doc:literal)*] $open:ident $vis:vis open struct $name:ident($view:ident) {
        $($body:tt)*
    } $($rest:tt)*) => {
        $crate::layout!(@auto_fields [] $name $view $vis true [$($doc)*] $($body)*);
        $crate::layout!(@munch [] false $($rest)*);
    };
    (@munch [$($doc:literal)*] $open:ident $vis:vis struct $name:ident($view:ident) {
        $($body:tt)*
    } $($rest:tt)*) => {
        $crate::layout!(@auto_fields [] $name $view $vis $open [$($doc)*] $($body)*);
        $crate::layout!(@munch [] false $($rest)*);
    };

    // Parse auto-offset field list: optional doc comments, `name: Type [out] [sync]`, separated by commas.
    (@auto_fields [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*]) => {
        $crate::layout!(@emit_auto $name $view $vis $open [$($doc)*] [$($acc)*]);
    };
    (@auto_fields [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*]
        $(#[doc = $fdoc:literal])* $field:ident : $($rest:tt)*
    ) => {
        $crate::layout!(@auto_field_ty [$($acc)*] $name $view $vis $open [$($doc)*] [$($fdoc)*] $field [] $($rest)*);
    };

    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] , $($rest:tt)*) => {
        $crate::layout!(@auto_fields [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [])] $name $view $vis $open [$($doc)*] $($rest)*);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+]) => {
        $crate::layout!(@emit_auto $name $view $vis $open [$($doc)*] [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [])]);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] out , $($rest:tt)*) => {
        $crate::layout!(@auto_fields [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [out])] $name $view $vis $open [$($doc)*] $($rest)*);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] out) => {
        $crate::layout!(@emit_auto $name $view $vis $open [$($doc)*] [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [out])]);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] sync , $($rest:tt)*) => {
        $crate::layout!(@auto_fields [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [sync])] $name $view $vis $open [$($doc)*] $($rest)*);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] sync) => {
        $crate::layout!(@emit_auto $name $view $vis $open [$($doc)*] [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [sync])]);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] out sync , $($rest:tt)*) => {
        $crate::layout!(@auto_fields [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [out sync])] $name $view $vis $open [$($doc)*] $($rest)*);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] out sync) => {
        $crate::layout!(@emit_auto $name $view $vis $open [$($doc)*] [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [out sync])]);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] sync out , $($rest:tt)*) => {
        $crate::layout!(@auto_fields [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [sync out])] $name $view $vis $open [$($doc)*] $($rest)*);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)+] sync out) => {
        $crate::layout!(@emit_auto $name $view $vis $open [$($doc)*] [$($acc)* ($field : [$($ty)+] [$($fdoc)*] [sync out])]);
    };
    (@auto_field_ty [$($acc:tt)*] $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [$($fdoc:literal)*] $field:ident [$($ty:tt)*] $tok:tt $($rest:tt)*) => {
        $crate::layout!(@auto_field_ty [$($acc)*] $name $view $vis $open [$($doc)*] [$($fdoc)*] $field [$($ty)* $tok] $($rest)*);
    };

    (@emit_explicit $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] $size:literal [
        $(($field:ident : $ty:ty = $offset:literal [$($fdoc:literal)*] [$($flag:ident)*]))*
    ]) => {
        $(#[doc = $doc])*
        #[derive(Debug, Clone, Copy)]
        $vis struct $name;

        $(#[doc = $doc])*
        #[doc = ""]
        #[doc = concat!("A view of a buffer holding a `", stringify!($name), "`.")]
        #[derive(Clone, Copy)]
        $vis struct $view<'a> {
            base: *mut u8,
            _region: ::core::marker::PhantomData<&'a ()>,
        }

        // SAFETY: every access is atomic, and the region outlives 'a.
        unsafe impl ::core::marker::Send for $view<'_> {}
        unsafe impl ::core::marker::Sync for $view<'_> {}

        impl $name {
            const __REXC_FIELDS: &'static [$crate::FieldDesc] = &[$($crate::layout!(@field $field $ty, $offset, [$($fdoc)*] $($flag)*)),*];
            pub const SIZE: usize = $size;
            pub const ALIGN: usize = $crate::layout::max_align(Self::__REXC_FIELDS);
            pub const OPEN: bool = $open;
            pub const DESC: &'static $crate::LayoutDesc = &$crate::LayoutDesc {
                name: stringify!($name),
                view: stringify!($view),
                size: Self::SIZE,
                align: Self::ALIGN,
                fields: Self::__REXC_FIELDS,
                doc: concat!($($doc, "\n",)* ""),
                open: Self::OPEN,
            };

            /// The byte offset of the field named `name`, or `None` if this layout has no such field.
            pub const fn field_offset(name: &str) -> ::core::option::Option<usize> {
                $crate::layout::field_offset(Self::DESC, name)
            }
        }

        const _: () = $crate::layout::validate($name::DESC);

        unsafe impl $crate::Field for $name {
            const KIND: $crate::Kind = $crate::Kind::Layout($name::DESC);
            type Ref<'a> = $view<'a>;
            #[inline(always)]
            unsafe fn make<'a>(ptr: *mut u8) -> $view<'a> {
                $view { base: ptr, _region: ::core::marker::PhantomData }
            }
        }

        unsafe impl $crate::Layout for $name {
            const DESC: &'static $crate::LayoutDesc = $name::DESC;
        }

        #[allow(dead_code)]
        impl<'a> $view<'a> {
            $(
                $(#[doc = $fdoc])*
                #[inline(always)]
                pub fn $field(&self) -> <$ty as $crate::Field>::Ref<'a> {
                    // SAFETY: the binding checked the base's alignment and the region's size; the
                    // declaration's checks put the field inside the layout, aligned.
                    unsafe { <$ty as $crate::Field>::make(self.base.add($offset)) }
                }
            )*

            /// The view's first byte.
            pub fn as_ptr(&self) -> *mut u8 {
                self.base
            }
        }
    };

    (@emit_auto $name:ident $view:ident $vis:vis $open:ident [$($doc:literal)*] [
        $(($field:ident : [$($ty:tt)+] [$($fdoc:literal)*] [$($flag:ident)*]))*
    ]) => {
        $(#[doc = $doc])*
        #[derive(Debug, Clone, Copy)]
        $vis struct $name;

        $(#[doc = $doc])*
        #[doc = ""]
        #[doc = concat!("A view of a buffer holding a `", stringify!($name), "`.")]
        #[derive(Clone, Copy)]
        $vis struct $view<'a> {
            base: *mut u8,
            _region: ::core::marker::PhantomData<&'a ()>,
        }

        // SAFETY: every access is atomic, and the region outlives 'a.
        unsafe impl ::core::marker::Send for $view<'_> {}
        unsafe impl ::core::marker::Sync for $view<'_> {}

        impl $name {
            const __REXC_FIELDS: &'static [$crate::FieldDesc] = &$crate::layout::repr_c_fields([
                $($crate::layout!(@field $field $($ty)+, 0, [$($fdoc)*] $($flag)*)),*
            ]);
            pub const SIZE: usize = $crate::layout::repr_c_size(Self::__REXC_FIELDS);
            pub const ALIGN: usize = $crate::layout::max_align(Self::__REXC_FIELDS);
            pub const OPEN: bool = $open;
            pub const DESC: &'static $crate::LayoutDesc = &$crate::LayoutDesc {
                name: stringify!($name),
                view: stringify!($view),
                size: Self::SIZE,
                align: Self::ALIGN,
                fields: Self::__REXC_FIELDS,
                doc: concat!($($doc, "\n",)* ""),
                open: Self::OPEN,
            };

            /// The byte offset of the field named `name`, or `None` if this layout has no such field.
            pub const fn field_offset(name: &str) -> ::core::option::Option<usize> {
                $crate::layout::field_offset(Self::DESC, name)
            }
        }

        const _: () = $crate::layout::validate($name::DESC);

        unsafe impl $crate::Field for $name {
            const KIND: $crate::Kind = $crate::Kind::Layout($name::DESC);
            type Ref<'a> = $view<'a>;
            #[inline(always)]
            unsafe fn make<'a>(ptr: *mut u8) -> $view<'a> {
                $view { base: ptr, _region: ::core::marker::PhantomData }
            }
        }

        unsafe impl $crate::Layout for $name {
            const DESC: &'static $crate::LayoutDesc = $name::DESC;
        }

        #[allow(dead_code)]
        impl<'a> $view<'a> {
            $(
                $(#[doc = $fdoc])*
                #[inline(always)]
                pub fn $field(&self) -> <$($ty)+ as $crate::Field>::Ref<'a> {
                    const OFFSET: usize = $crate::layout::expect_field_offset($name::DESC, stringify!($field));
                    // SAFETY: the binding checked the base's alignment and the region's size; the
                    // declaration's checks put the field inside the layout, aligned.
                    unsafe { <$($ty)+ as $crate::Field>::make(self.base.add(OFFSET)) }
                }
            )*

            /// The view's first byte.
            pub fn as_ptr(&self) -> *mut u8 {
                self.base
            }
        }
    };

    (@field $field:ident $ty:ty, $offset:expr, [$($fdoc:literal)*] $($flag:ident)*) => {
        $crate::FieldDesc {
            name: stringify!($field),
            kind: <$ty as $crate::Field>::KIND,
            offset: $offset,
            out: $crate::layout!(@has out $($flag)*),
            sync: $crate::layout!(@has sync $($flag)*),
            doc: concat!($($fdoc, "\n",)* ""),
        }
    };

    (@has out) => { false };
    (@has out out $($rest:ident)*) => { true };
    (@has out $other:ident $($rest:ident)*) => { $crate::layout!(@has out $($rest)*) };
    (@has sync) => { false };
    (@has sync sync $($rest:ident)*) => { true };
    (@has sync $other:ident $($rest:ident)*) => { $crate::layout!(@has sync $($rest)*) };

    ($($tokens:tt)*) => {
        $crate::layout!(@munch [] false $($tokens)*);
    };
}

/// Where two canonical texts first differ, in words: names the layout and the field.
/// `ours` is Rust's text, `theirs` the one recorded in the buffer by `side`.
pub fn describe_drift(ours: &str, theirs: &str, side: &str) -> String {
    let (ours_layouts, theirs_layouts) = (parse(ours), parse(theirs));
    let (Some(root), Some(their_root)) = (ours_layouts.first(), theirs_layouts.first()) else {
        return format!("the layout recorded by {side} ({theirs}) is not Rust's ({ours})");
    };
    if root.name != their_root.name {
        return format!(
            "the buffer holds a layout {} (recorded by {side}), but Rust bound {}",
            their_root.name, root.name
        );
    }
    for layout in &ours_layouts {
        let Some(theirs) = theirs_layouts.iter().find(|it| it.name == layout.name) else {
            return format!("layout {}: missing on {side}", layout.name);
        };
        if let Some(text) = compare(layout, theirs, side) {
            return format!("layout {}: {text}", layout.name);
        }
    }
    for layout in &theirs_layouts {
        if !ours_layouts.iter().any(|it| it.name == layout.name) {
            return format!("layout {}: exists only on {side}", layout.name);
        }
    }
    format!("the layout recorded by {side} differs from Rust's")
}

struct Parsed<'t> {
    name: &'t str,
    size: &'t str,
    fields: Vec<(&'t str, &'t str, &'t str)>,
}

fn parse(text: &str) -> Vec<Parsed<'_>> {
    let mut out = Vec::new();
    for part in text.split('+').filter(|it| !it.is_empty()) {
        let (Some(open), Some(close)) = (part.find('('), part.find(')')) else { continue };
        let name = &part[..open];
        let size = part[open + 1..close].split('/').next().unwrap_or("");
        let body = part[close + 1..].trim_start_matches('{').trim_end_matches('}');
        let mut fields = Vec::new();
        for field in split_fields(body) {
            let Some((name, rest)) = field.split_once(':') else { continue };
            let Some((kind, offset)) = rest.rsplit_once('@') else { continue };
            fields.push((name, kind, offset));
        }
        out.push(Parsed { name, size, fields });
    }
    out
}

/// Splits a body on the commas outside `[...]`.
fn split_fields(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, c) in body.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < body.len() {
        out.push(&body[start..]);
    }
    out
}

fn compare(ours: &Parsed<'_>, theirs: &Parsed<'_>, side: &str) -> Option<String> {
    for (name, kind, offset) in &ours.fields {
        match theirs.fields.iter().find(|it| it.0 == *name) {
            None => return Some(format!("field '{name}' is missing on {side}")),
            Some((_, their_kind, their_offset)) if (kind, offset) != (their_kind, their_offset) => {
                return Some(format!(
                    "field '{name}' is {kind} at {offset} in Rust but {their_kind} at {their_offset} on {side}"
                ));
            }
            Some(_) => {}
        }
    }
    if let Some((name, kind, offset)) = theirs.fields.iter().find(|it| !ours.fields.iter().any(|o| o.0 == it.0)) {
        return Some(format!("field '{name}' ({kind} at {offset}) exists only on {side}"));
    }
    if ours.size != theirs.size {
        return Some(format!("it is {} bytes in Rust but {} on {side}", ours.size, theirs.size));
    }
    if !ours.fields.iter().map(|f| f.0).eq(theirs.fields.iter().map(|f| f.0)) {
        return Some(format!("its fields are declared in another order on {side}"));
    }
    None
}
