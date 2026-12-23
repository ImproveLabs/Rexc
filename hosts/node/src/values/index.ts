/**
 * Rust modules in a page of an app's own web view, without WebAssembly: the page's half of `rexc::js::values`. The app
 * gives it a way to ask that returns at once, such as `prompt()` in a WKWebView, and hands `receive` what Rust has for
 * the page later.
 */
export { openRexcModules, type RexcPageModules } from "./modules.ts";
export { RexcPage, type Ask, type Described, type Member, type PageOptions } from "./page.ts";
