#include "Scope.h"
namespace rexc::js {
void Queue::close() {
  std::vector<Event> discard;
  std::lock_guard guard(mutex);
  closed = true;
  discard.swap(pending);
}
void Queue::push(Event event) {
  {
    std::lock_guard guard(mutex);
    if (closed) return;
    pending.push_back(std::move(event));
    if (pending.size() != 1) return;
  }
  schedule([weak = scope] {
    if (auto owner = weak.lock(); owner && !owner->closed) owner->queue->drain(*owner);
  });
}
void Queue::drain(Scope& owner) {
  std::vector<Event> batch;
  {
    std::lock_guard guard(mutex);
    batch.swap(pending);
  }
  RexcJsCall call(owner.rt, owner.keys, owner, nullptr, 0);
  for (auto& event : batch) {
    if (owner.closed) break;
    owner.deliver(event, call);
  }
}
void post(void* raw, uint32_t method, RexcJsJob job) noexcept try {
  auto& t = *static_cast<Ticket*>(raw);
  t.queue->push({t.id, t.listener, method, job});
} catch (...) {
}
void release(void* raw) noexcept try {
  std::unique_ptr<Ticket> t(static_cast<Ticket*>(raw));
  if (t && t->listener) t->queue->push({t->id, true, 0, {}});
} catch (...) {
}
}  // namespace rexc::js
