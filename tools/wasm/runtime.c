/* Minimal WASI runtime shim for the wasm32-wasi preview (ADR 0064).
 * Only printing scalar values/strings, checked integer arithmetic and exit
 * are provided. Heap collections, networking and C FFI are rejected by the
 * LLVM emitter before this object is linked. */
#include <stdint.h>

__attribute__((import_module("wasi_snapshot_preview1"), import_name("fd_write")))
int fd_write(int fd, const void *iovs, int iovs_len, int *nwritten);
__attribute__((import_module("wasi_snapshot_preview1"), import_name("proc_exit")))
void proc_exit(int code);

typedef struct {
  const char *buf;
  int len;
} iovec;

static void say(const char *buf, int len) {
  iovec v = {buf, len};
  int n = 0;
  fd_write(1, &v, 1, &n);
}

void kode_print_str(int64_t p) {
  const char *s = (const char *)(uint32_t)p;
  int64_t len = *(const int64_t *)(s + 16);
  if (len > 0)
    say(s + 24, (int)len);
}

void kode_print_nl(void) { say("\n", 1); }
void kode_print_sep(void) { say(" ", 1); }

void kode_print_bool(int64_t b) {
  if (b)
    say("true", 4);
  else
    say("false", 5);
}

void kode_print_int(int64_t v) {
  char buf[24];
  int i = 24;
  uint64_t u;
  if (v < 0) {
    buf[--i] = '-';
    u = (uint64_t)(-(v + 1)) + 1;
  } else {
    u = (uint64_t)v;
  }
  do {
    buf[--i] = (char)('0' + (u % 10));
    u /= 10;
  } while (u);
  say(buf + i, 24 - i);
}

void kode_print_float(double v) {
  /* Float printing is not in the first wasm slice; the emitter rejects it. */
  (void)v;
}

void kode_rt_init(void) {}
void kode_rt_finish(void) {}
void kode_retain(int64_t p) { (void)p; }
void kode_release(int64_t p) { (void)p; }
void kode_div_zero(void) { proc_exit(1); }
void kode_int_overflow_div(void) { proc_exit(1); }
void kode_exit(int64_t code) { proc_exit((int)code); }

int64_t kode_int_add_checked(int64_t a, int64_t b) {
  int64_t r;
  if (__builtin_add_overflow(a, b, &r))
    proc_exit(1);
  return r;
}

int64_t kode_int_sub_checked(int64_t a, int64_t b) {
  int64_t r;
  if (__builtin_sub_overflow(a, b, &r))
    proc_exit(1);
  return r;
}

int64_t kode_int_mul_checked(int64_t a, int64_t b) {
  int64_t r;
  if (__builtin_mul_overflow(a, b, &r))
    proc_exit(1);
  return r;
}

int64_t kode_int_neg_checked(int64_t a) {
  int64_t r;
  if (__builtin_sub_overflow(0, a, &r))
    proc_exit(1);
  return r;
}

extern int main(void);
void _start(void) { proc_exit(main()); }
