export { rexcWebEncode } from "./arguments.ts";
export {
  rexcWebReady,
  rexcWebRustSyncClosureTableSize,
  type RexcWebReadyOptions,
} from "./ready.ts";
export {
  assertReady,
  rexcWebBind,
  rexcWebBindAsync,
  rexcWebDirect,
  rexcWebInvoke,
  rexcWebInvokeAsync,
  rexcWebDisposeObject,
  rexcWebAddModuleListener,
  RexcWebHost,
  type PlatformHalf,
  type PlatformMember,
} from "./host.ts";
export {
  rexcWebObjectHandle,
  rexcWebOwnObject,
  rexcWebReleaseObject,
  type RexcWebHandle,
} from "./objects.ts";
export {
  rexcWebRetainClosure,
  rexcWebReleaseClosure,
  rexcWebCallClosure,
  rexcWebClosureTableSize,
} from "./closures.ts";