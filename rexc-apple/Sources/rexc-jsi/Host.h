#pragma once

#include <functional>
#include <jsi/jsi.h>

namespace rexc::js {
// One Modules instance per runtime. On its JavaScript thread call modules.attach(rt, host)
// before the first get(), and modules.close(rt) before invalidation while JSI still works.
// Do not keep the engine alive through these callbacks.
struct Host {
  // From any thread, enqueue for a later turn on this runtime's JavaScript thread.
  // Never run inline or wait. A queued task is harmless after close. Discard one (destroy it unrun) only when the
  // runtime will run nothing more: Rexc then stops queueing for it.
  std::function<void(std::function<void()>)> post;

  // On the JavaScript thread. Report a listener exception without throwing.
  std::function<void(facebook::jsi::Runtime&, const facebook::jsi::JSError&)> report;
};
}  // namespace rexc::js
