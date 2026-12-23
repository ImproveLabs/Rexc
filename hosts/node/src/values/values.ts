// A call's values as JSON text, as `crates/rexc/src/js/values/wire.rs` reads and writes them: what JSON has no form for is
// an object with a `$rexc` property.
const TAG = "$rexc";

/** What the page keeps for Rust while it writes and reads values. */
export interface References {
  /** A number for a function of the page. `receiver` is the object it was read from. */
  keep(fn: Function, receiver: object | undefined): number;
  /** The number of a wrapped Rust object, or undefined for any other. Throws for a disposed one. */
  objectOf(value: object): number | undefined;
  /** What the page has for a Rust object that Rust gave it. */
  wrap(type: string, id: number): unknown;
}

const kindOf = (value: object): string => Object.prototype.toString.call(value);

function property(object: object, key: string, value: unknown): void {
  // Assigning to `__proto__` would change the prototype.
  Object.defineProperty(object, key, { value, writable: true, enumerable: true, configurable: true });
}

function tagged(tag: string, value?: unknown): object {
  return value === undefined ? { [TAG]: tag } : { [TAG]: tag, value };
}

function numberValue(value: number): unknown {
  if (Number.isFinite(value) && !Object.is(value, -0)) return value;
  return tagged("number", Object.is(value, -0) ? "-0" : String(value));
}

/** Own enumerable properties, and a class instance's methods: a listener may be either. */
function keysOf(value: object): string[] {
  const keys = Object.keys(value);
  for (
    let prototype = Object.getPrototypeOf(value) as object | null;
    prototype !== null && Object.getPrototypeOf(prototype) !== null;
    prototype = Object.getPrototypeOf(prototype) as object | null
  ) {
    for (const [key, { value: member }] of Object.entries(Object.getOwnPropertyDescriptors(prototype))) {
      if (typeof member === "function" && key !== "constructor" && !keys.includes(key)) keys.push(key);
    }
  }
  return keys;
}

/** `value` as something `JSON.stringify` writes for Rust. Each property is read once. */
export function toWire(value: unknown, references: References, receiver?: object): unknown {
  switch (typeof value) {
    case "undefined":
      return tagged("undefined");
    case "number":
      return numberValue(value);
    case "bigint":
      return tagged("bigint", String(value));
    case "string":
      // Rust's text has no lone surrogates.
      return value.toWellFormed();
    case "symbol":
      return tagged("symbol");
    case "function":
      return tagged("function", references.keep(value, receiver));
    case "boolean":
      return value;
    default:
  }
  const object = value as object | null;
  if (object === null) return null;
  if (Array.isArray(object)) {
    return Array.from({ length: object.length }, (_, index) => toWire(object[index], references));
  }
  const id = references.objectOf(object);
  if (id !== undefined) return tagged("object", id);
  const kind = kindOf(object);
  if (kind === "[object Uint8Array]") return tagged("bytes", (object as Uint8Array).toBase64());
  if (kind === "[object Date]") return tagged("date", numberValue((object as Date).getTime()));
  if (ArrayBuffer.isView(object)) return {};
  const keys = keysOf(object);
  const read = (key: string) => toWire((object as Record<string, unknown>)[key], references, object);
  if (keys.includes(TAG)) return tagged("record", keys.map((key) => [key.toWellFormed(), read(key)]));
  const fields = {};
  for (const key of keys) property(fields, key.toWellFormed(), read(key));
  return fields;
}

/** The value that `wire`, which `JSON.parse` made of Rust's text, stands for. */
export function fromWire(wire: unknown, references: References): unknown {
  if (typeof wire !== "object" || wire === null) return wire;
  if (Array.isArray(wire)) {
    for (let index = 0; index < wire.length; index++) wire[index] = fromWire(wire[index], references);
    return wire;
  }
  const { [TAG]: tag, value, type } = wire as { [TAG]?: string; value?: unknown; type?: string };
  switch (tag) {
    case undefined:
      for (const [key, field] of Object.entries(wire)) {
        const read = fromWire(field, references);
        if (read !== field) property(wire, key, read);
      }
      return wire;
    case "undefined":
      return undefined;
    case "number":
      return Number(value);
    case "bigint":
      return BigInt(value as string);
    case "date":
      return new Date(fromWire(value, references) as number);
    case "bytes":
      return Uint8Array.fromBase64(value as string);
    case "object":
      return references.wrap(type!, value as number);
    case "record": {
      const record = {};
      for (const [key, field] of value as [string, unknown][]) property(record, key, fromWire(field, references));
      return record;
    }
    default:
      throw new Error(`Rexc: unknown value ${tag}`);
  }
}
