import { fromWire, toWire, type References } from "./values.ts";

/** Hands a call's text to Rust and returns its answer (`rexc::js::values::Page::answer`), as `prompt()` can in a web view. */
export type Ask = (request: string) => string;

export interface Member {
  readonly name: string;
  readonly arity: number;
  readonly isAsync: boolean;
  readonly isGetter: boolean;
}

/** A Rust module, or a type of Rust objects. */
export interface Described {
  readonly name: string;
  readonly fingerprint: string;
  readonly members: readonly Member[];
}

interface Failure {
  readonly code: string;
  readonly message: string;
  readonly fields: Record<string, unknown>;
}

interface Answer {
  readonly value?: unknown;
  readonly error?: Failure;
  readonly pending?: true;
  /** The page's functions that Rust keeps, once for each listener. */
  readonly held?: readonly number[];
  readonly types?: readonly Described[];
}

type Event = Answer & {
  readonly settle?: number;
  readonly notify?: number;
  readonly args?: readonly unknown[];
  readonly release?: readonly number[];
};

export interface PageOptions {
  /** What the page has for a Rust object: by default its bare number, as the generated web bindings expect. */
  readonly wrap?: (type: string, id: number) => unknown;
  /** The number of a wrapped object, which `wrap` made. */
  readonly objectOf?: (value: object) => number | undefined;
  /** Hears of each type of objects before the first of its objects. */
  readonly onType?: (type: Described) => void;
  /** An exception of a listener that Rust called. Without this it is reported as uncaught. */
  readonly onListenerError?: (error: unknown) => void;
}

interface Kept {
  readonly fn: Function;
  readonly receiver: object | undefined;
  /** How many of Rust's listeners it serves, and one while the page retains it. */
  holds: number;
}

interface Pending {
  resolve(value: unknown): void;
  reject(error: unknown): void;
}

/** A page's calls to the Rust modules of the app whose web view it is in. */
export class RexcPage {
  /** The modules that Rust lets the page call. */
  readonly modules: readonly Described[];
  readonly #ask: Ask;
  readonly #options: PageOptions;
  readonly #kept = new Map<number, Kept>();
  readonly #pending = new Map<number, Pending>();
  #next = 1;

  /** Opens the page: Rust lets go of what an earlier script of the same web view held. */
  constructor(ask: Ask, options: PageOptions = {}) {
    this.#ask = ask;
    this.#options = options;
    const { modules, error } = JSON.parse(ask(JSON.stringify({ op: "open" }))) as Answer & {
      readonly modules?: readonly Described[];
    };
    if (!modules) throw this.#error(error!);
    this.modules = modules;
  }

  /** Calls a member of a module; of a type of objects, whose first argument is the object. */
  invoke(module: string, member: string, args: readonly unknown[]): unknown {
    const answer = this.#call(module, member, args);
    if (answer.error) throw this.#error(answer.error);
    return this.#read(answer.value);
  }

  /** Calls a member that answers later. An abort of `signal` rejects at once and cancels the Rust future. */
  invokeAsync(module: string, member: string, args: readonly unknown[], signal?: AbortSignal): Promise<unknown> {
    const promise = this.#next++;
    return new Promise((resolve, reject) => {
      if (signal?.aborted) {
        reject(abortReason(signal));
        return;
      }
      const abort = () => {
        if (!this.#pending.delete(promise)) return;
        signal!.removeEventListener("abort", abort);
        this.#ask(JSON.stringify({ op: "abort", promise }));
        reject(abortReason(signal!));
      };
      const settle = <T>(done: (value: T) => void) => (value: T) => {
        signal?.removeEventListener("abort", abort);
        done(value);
      };
      const pending = { resolve: settle(resolve), reject: settle(reject) };
      this.#pending.set(promise, pending);
      try {
        signal?.addEventListener("abort", abort);
        // Adding a listener runs the page's code, which may have aborted.
        if (!this.#pending.has(promise)) return;
        this.#settle(promise, this.#call(module, member, args, promise));
      } catch (error) {
        this.#pending.delete(promise);
        pending.reject(error);
      }
    });
  }

  /** Gives back one reference to each of these Rust objects. */
  returnObjects(objects: readonly number[]): void {
    if (objects.length > 0) this.#ask(JSON.stringify({ op: "return", objects }));
  }

  /**
   * Keeps a listener of a generated web binding, as `rexcWebRetainClosure` does, until `releaseClosure` and until Rust
   * lets go of it too. A call takes the number in the listener's place, where objects are numbers.
   */
  retainClosure(fn: (args: unknown) => unknown): number {
    const id = this.#next++;
    this.#kept.set(id, { fn, receiver: undefined, holds: 1 });
    return id;
  }

  /** Ends the page's own hold on the listener. */
  releaseClosure(id: number): void {
    this.#let(id);
  }

  /** Takes what Rust has for the page: the text of `rexc::js::values::Page::take`. */
  receive(events: string): void {
    for (const event of JSON.parse(events) as Event[]) {
      this.#learn(event.types);
      if (event.settle !== undefined) {
        this.#settle(event.settle, event);
      } else if (event.notify !== undefined) {
        this.#notify(event.notify, event.args!);
      } else if (event.error) {
        this.#report(this.#error(event.error));
      } else {
        for (const id of event.release ?? []) this.#let(id);
      }
    }
  }

  /** How many functions of the page are kept for Rust. */
  get held(): number {
    return this.#kept.size;
  }

  #call(module: string, member: string, args: readonly unknown[], promise?: number): Answer {
    const offered: number[] = [];
    try {
      const references: References = {
        keep: (fn, receiver) => {
          const id = this.#next++;
          this.#kept.set(id, { fn, receiver, holds: 0 });
          offered.push(id);
          return id;
        },
        objectOf: (value) => this.#options.objectOf?.(value),
        wrap: () => undefined,
      };
      const call = {
        op: "call",
        module,
        member,
        args: args.map((argument) => toWire(argument, references)),
        promise,
        numbered: this.#options.wrap === undefined,
      };
      const answer = JSON.parse(this.#ask(JSON.stringify(call))) as Answer;
      for (const id of answer.held ?? []) this.#kept.get(id)!.holds++;
      this.#learn(answer.types);
      return answer;
    } finally {
      for (const id of offered) if (this.#kept.get(id)?.holds === 0) this.#kept.delete(id);
    }
  }

  #settle(promise: number, answer: Answer): void {
    if (answer.pending) return;
    const pending = this.#pending.get(promise);
    if (!pending) return;
    this.#pending.delete(promise);
    if (answer.error) pending.reject(this.#error(answer.error));
    else pending.resolve(this.#read(answer.value));
  }

  #notify(id: number, args: readonly unknown[]): void {
    const kept = this.#kept.get(id);
    if (!kept) return;
    try {
      Reflect.apply(kept.fn, kept.receiver, args.map((argument) => this.#read(argument)));
    } catch (error) {
      this.#report(error);
    }
  }

  #report(error: unknown): void {
    if (this.#options.onListenerError) this.#options.onListenerError(error);
    else reportError(error);
  }

  #let(id: number): void {
    const kept = this.#kept.get(id);
    if (kept && --kept.holds === 0) this.#kept.delete(id);
  }

  #learn(types: readonly Described[] = []): void {
    for (const type of types) this.#options.onType?.(type);
  }

  #read(value: unknown): unknown {
    return fromWire(value, {
      keep: () => 0,
      objectOf: () => undefined,
      wrap: this.#options.wrap ?? ((_, id) => id),
    });
  }

  #error({ code, message, fields }: Failure): Error {
    const error = Object.assign(new Error(message), { code });
    for (const [key, value] of Object.entries(fields)) {
      Object.defineProperty(error, key, { value: this.#read(value), writable: true, enumerable: true, configurable: true });
    }
    return error;
  }
}

function abortReason(signal: AbortSignal): unknown {
  const { reason } = signal;
  if (reason !== undefined) return reason;
  return Object.assign(new Error("Aborted"), { name: "AbortError", code: "ABORT_ERR" });
}
