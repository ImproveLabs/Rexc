import { RexcPage, type Ask, type Described, type Member } from "./page.ts";

type Module = Record<string, unknown>;

interface State {
  readonly type: string;
  /** 0 once it was disposed. */
  id: number;
}

/** Rust's modules as the objects that generated bindings find in `globalThis.expo.modules` elsewhere. */
export interface RexcPageModules {
  readonly page: RexcPage;
  readonly modules: Readonly<Record<string, Module>>;
}

function coded(code: string, message: string): Error {
  return Object.assign(new Error(message), { code });
}

/** Opens the page and builds an object for each module, with wrappers of their own for Rust's objects. */
export function openRexcModules(
  ask: Ask,
  options: { readonly onListenerError?: (error: unknown) => void } = {},
): RexcPageModules {
  const states = new WeakMap<object, State>();
  const wrappers = new Map<number, WeakRef<object>>();
  const prototypes = new Map<string, object>();
  /** Members that generated bindings name, by type: an older app lacks some. */
  const expected = new Map<string, Set<string>>();
  let returned: number[] = [];

  const giveBack = () => {
    const objects = returned;
    returned = [];
    page.returnObjects(objects);
  };
  const giveBackSoon = (id: number) => {
    if (returned.push(id) === 1) queueMicrotask(giveBack);
  };
  const collected = new FinalizationRegistry<number>((id) => {
    if (wrappers.get(id)?.deref() === undefined) wrappers.delete(id);
    giveBackSoon(id);
  });

  const objectOf = (value: object): number | undefined => {
    const state = states.get(value);
    if (state?.id === 0) throw coded("ERR_REXC_DISPOSED", `${state.type} has been disposed`);
    return state?.id;
  };

  const page = new RexcPage(ask, {
    ...options,
    objectOf,
    onType: ({ name, members }) => {
      const prototype = {};
      for (const member of members) defineMember(prototype, name, member);
      const dispose = {
        value: function dispose(this: object) {
          const state = states.get(this);
          if (state?.type !== name) throw coded("ERR_REXC_ARGUMENT", `expected ${name}`);
          if (state.id === 0) return;
          returned.push(state.id);
          wrappers.delete(state.id);
          collected.unregister(state);
          state.id = 0;
          giveBack();
        },
        writable: true,
        configurable: true,
      };
      Object.defineProperties(prototype, { dispose, [Symbol.dispose]: dispose });
      prototypes.set(name, prototype);
      defineMissing(name);
    },
    wrap: (type, id) => {
      const known = wrappers.get(id)?.deref();
      if (known) {
        // The wrapper has a reference already.
        giveBackSoon(id);
        return known;
      }
      const wrapper = Object.create(prototypes.get(type)!) as object;
      const state = { type, id };
      states.set(wrapper, state);
      wrappers.set(id, new WeakRef(wrapper));
      collected.register(wrapper, id, state);
      return wrapper;
    },
  });

  /** A member as a host function: with its name, its arity as `length`, and an optional `{ signal }` after an async one's arguments. */
  function memberFunction(module: string, { name, arity, isAsync }: Member, ofObject: boolean): Function {
    const fn = function (this: unknown, ...args: unknown[]): unknown {
      const all = ofObject ? [this, ...args] : args;
      if (!isAsync) return page.invoke(module, name, all);
      const signal = (args[arity] as { signal?: AbortSignal } | null | undefined)?.signal;
      return page.invokeAsync(module, name, all, signal);
    };
    return Object.defineProperties(fn, {
      name: { value: name, configurable: true },
      length: { value: arity, configurable: true },
    });
  }

  function defineMember(prototype: object, type: string, member: Member): void {
    const fn = memberFunction(type, member, true);
    Object.defineProperty(
      prototype,
      member.name,
      member.isGetter
        ? { get: fn as () => unknown, configurable: true }
        : { value: fn, writable: true, enumerable: true, configurable: true },
    );
  }

  function defineMissing(type: string): void {
    const prototype = prototypes.get(type);
    if (!prototype) return;
    for (const name of expected.get(type) ?? []) {
      if (name in prototype) continue;
      Object.defineProperty(prototype, name, {
        get() {
          throw coded("ERR_REXC_DRIFT", `${type}.${name} is missing from the installed app. Rebuild the app.`);
        },
        configurable: true,
      });
    }
  }

  function expect(types: Record<string, readonly string[]>): void {
    for (const [type, names] of Object.entries(types)) {
      expected.set(type, new Set([...(expected.get(type) ?? []), ...names]));
      defineMissing(type);
    }
  }

  function moduleObject({ name, fingerprint, members }: Described): Module {
    const module: Module = { __rexcFingerprint: fingerprint, __rexcExpect: expect };
    for (const member of members) module[member.name] = memberFunction(name, member, false);
    return module;
  }

  return { page, modules: Object.fromEntries(page.modules.map((module) => [module.name, moduleObject(module)])) };
}
