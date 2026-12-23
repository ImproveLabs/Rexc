# Rust modules in a web view's page

The Hermes harness's fixture (`../rexc-js-tests/src`, compiled unchanged) answered through `rexc`'s `values` feature, the
rexc_js.h table over JSON text. `test.ts` builds it and runs each script under Bun with the globals `Runner.cpp` installs
(`runner.ts`), where `bun:ffi` stands in for the web view: `test.js`, `drift.js`, `gate.js` and `lifetimes.js` from
`../rexc-js-tests`, unchanged. `lifecycle.ts` adds the page's own cases, one process each.

```sh
bun test.ts
```
