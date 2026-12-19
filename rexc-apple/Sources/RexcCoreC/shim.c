#include "rexc_apple.h"

static _Thread_local void *rexc_tls_completed = NULL;

void *rexc_tls_swap_completed(void *next) {
  void *prev = rexc_tls_completed;
  rexc_tls_completed = next;
  return prev;
}

void rexc_tls_set_completed(void *ctx) {
  rexc_tls_completed = ctx;
}
