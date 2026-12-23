import { rexcWebCallClosure } from "../../src/web/index.ts";

let caption = "";
let attachment: unknown = null;

export const WebFixturePlatform: Record<
  string,
  Record<string, (...args: unknown[]) => unknown | Promise<unknown>>
> = {
  WebFixture: {
    echoScale(scale: unknown) {
      if (scale === "idle") return scale;
      if (typeof scale === "number") return scale < 0 ? "invalid" : scale;
      if (scale && typeof scale === "object" && "low" in scale && !("type" in scale)) return scale;
      return undefined;
    },
    add(a: unknown, b: unknown) {
      return (a as number) + (b as number);
    },
    echo(text: unknown) {
      return text;
    },
    reversed(data: unknown) {
      const bytes = data as Uint8Array;
      return bytes.slice().reverse();
    },
    maybeReversed(data: unknown) {
      return data === null ? null : (data as Uint8Array).slice().reverse();
    },
    maybe(value: unknown) {
      return value ?? null;
    },
    sorted(values: unknown) {
      return [...(values as number[])].sort((a, b) => a - b);
    },
    flip(value: unknown) {
      return !(value as boolean);
    },
    label() {
      return "web-fixture";
    },
    runCallback(id: unknown) {
      return rexcWebCallClosure(id as number, [2]) as number;
    },
    visitBlob(bytes: unknown, name: unknown, id: unknown) {
      return rexcWebCallClosure(id as number, [bytes, name]) as number;
    },
    runWideCallbacks(values: unknown, scale: unknown, total: unknown) {
      const scaled = rexcWebCallClosure(scale as number, [10, 4]) as number;
      return scaled + (rexcWebCallClosure(total as number, [values]) as number);
    },
    touchBuffer(buffer: unknown) {
      const copy = (buffer as Uint8Array).slice();
      if (copy.length > 0) copy[0] = 9;
      return [copy.length > 0 ? copy[0] : 0, copy];
    },
    activityLabel(activity: unknown) {
      return `activity ${activity as number}`;
    },
    sharedKind(value: unknown) {
      return (value as { kind: string }).kind;
    },
    caption(value?: unknown) {
      if (value === undefined) return caption;
      caption = value as string;
      return undefined;
    },
    attachment(value?: unknown) {
      if (value === undefined) return attachment;
      attachment = value;
      return undefined;
    },
    async echoOwner(owner: unknown) {
      return owner;
    },
    echoDelayed(text: unknown) {
      return new Promise((resolve) => {
        setTimeout(() => resolve(text), 8);
      });
    },
    delayed(ms: unknown) {
      const delayMs = ms as number;
      if (delayMs === -1) {
        return Promise.reject(
          Object.assign(new Error("delayed rejected"), { code: "ERR_REXC_WEB_ASYNC" }),
        );
      }
      return new Promise((resolve) => {
        const delay = Math.min(Math.max(delayMs, 0), 30);
        setTimeout(() => resolve(delayMs), delay);
      });
    },
  },
};