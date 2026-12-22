#include "Scope.h"
namespace rexc::js {
namespace {
// The one task that drains what is queued. A host discards it only when its runtime is gone (Host.h), and then nothing
// would drain the queue again: it is closed, so events don't pile up in it.
struct Drain {
  std::weak_ptr<Queue> queue;
  bool taken = false;
  explicit Drain(std::weak_ptr<Queue> queue) : queue(std::move(queue)) {}
  Drain(const Drain&) = delete;
  Drain& operator=(const Drain&) = delete;
  ~Drain() {
    if (taken) return;
    if (auto left = queue.lock()) left->close();
  }
};
}  // namespace
void Queue::attach(Schedule host) {
  if (!host) return;
  std::lock_guard guard(mutex);
  schedule = std::make_shared<const Schedule>(std::move(host));
  attached = true;
}
void Queue::close() {
  // Destroyed after the lock is released: dropping a job runs Rust code, which can post.
  std::vector<Event> discard;
  std::shared_ptr<const Schedule> host;
  std::lock_guard guard(mutex);
  closed = true;
  discard.swap(pending);
  host.swap(schedule);
}
void Queue::push(Event event) {
  std::shared_ptr<const Schedule> host;
  {
    std::lock_guard guard(mutex);
    if (closed) return;
    pending.push_back(std::move(event));
    if (pending.size() != 1) return;
    host = schedule;
  }
  (*host)([weak = scope, task = std::make_shared<Drain>(weak_from_this())] {
    task->taken = true;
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
