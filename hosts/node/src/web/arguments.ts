// Handle conversion runs before wasm can validate the original JavaScript value.
function plainObject(value: unknown): boolean {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}

class ArgumentError extends Error {
  readonly code = "ERR_REXC_ARGUMENT";
}

function argument<T>(expected: string, convert: () => T): T {
  try {
    return convert();
  } catch (cause) {
    // Property access and enumeration can also throw on getters and proxies.
    if (cause instanceof ArgumentError) throw cause;
    // A disposed object inside the value is reported as one passed by itself.
    if ((cause as { code?: unknown } | null)?.code === "ERR_REXC_DISPOSED") throw cause;
    throw new ArgumentError(`Expected ${expected}`, { cause });
  }
}

export const rexcWebEncode = {
  record<T extends object>(name: string, value: T, encode: (record: T) => unknown): unknown {
    return argument(`a plain ${name} object`, () => {
      if (!plainObject(value)) throw new TypeError("Invalid record");
      // Read each property once so the tag and the fields we pass to wasm agree.
      return encode({ ...value });
    });
  },

  list<T>(value: readonly T[], encode: (item: T) => unknown): unknown[] {
    return argument("an array", () => {
      if (!Array.isArray(value)) throw new TypeError("Invalid list");
      // Never call a user-supplied map method or iterator.
      const result: unknown[] = [];
      for (let i = 0; i < value.length; ++i) result.push(encode(value[i]!));
      return result;
    });
  },

  map<T>(value: Record<string, T>, encode: (item: T) => unknown): Record<string, unknown> {
    return argument("a plain dictionary", () => {
      if (!plainObject(value)) throw new TypeError("Invalid dictionary");
      return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, encode(item)]));
    });
  },
};
