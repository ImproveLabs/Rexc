// `bun test --preload` / `node --import`: loads `.rexc/node/rexc_node.node` into `globalThis.expo.modules`
// when present, warning instead of throwing if the add-on has not been built yet.
import { ensureRexcRustLoaded } from "./rust.ts";

ensureRexcRustLoaded({ optional: true });
