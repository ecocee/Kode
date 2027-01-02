/* Tier-0 C11 runtime for minimal and scalar/string Kode programs (ADR 0071).
 * Matches ABI 0006 and LAYOUT_TAG (`layout=3`, `list-v1`, `map-v1`).
 * Compiled with -ffunction-sections -fdata-sections so unused functions drop. */

#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#if defined(_WIN32)
#include <fcntl.h>
#include <io.h>
#endif

#define KODE_KIND_STR 1

typedef struct {
    _Atomic int64_t rc;
    int64_t kind;
} KodeHeader;

typedef struct {
    KodeHeader hdr;
    int64_t len;
    char bytes[];
} KodeStr;

/* Compile-time ABI 0006 / layout=3 verification against KODE_RT_LAYOUT. */
_Static_assert(sizeof(KodeHeader) == 16, "ABI 0006 requires 16-byte header");
_Static_assert(offsetof(KodeHeader, rc) == 0, "ABI 0006 requires rc at offset 0");
_Static_assert(offsetof(KodeHeader, kind) == 8, "ABI 0006 requires kind at offset 8");
_Static_assert(offsetof(KodeStr, len) == 16, "ABI 0006 requires string len at offset 16");
_Static_assert(offsetof(KodeStr, bytes) == 24, "ABI 0006 requires string bytes at offset 24");

const char KODE_RT_LAYOUT[] =
    "kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/"
    "weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/"
    "data=32/map=map-v1/mapptr=16";

void kode_rt_abi_0006(void) {}

#if defined(_WIN32)
int32_t _fltused = 0;
#endif

static _Atomic bool g_count_live = false;
static _Atomic int64_t g_live = 0;

static void bump_live(int64_t delta) {
    if (atomic_load_explicit(&g_count_live, memory_order_relaxed)) {
        atomic_fetch_add_explicit(&g_live, delta, memory_order_relaxed);
    }
}

static void fatal_msg(const char *msg) {
    fputs(msg, stderr);
    fputc('\n', stderr);
    fflush(stderr);
    exit(1);
}

static KodeStr *alloc_str(int64_t len) {
    if (len < 0) {
        fatal_msg("kode: error: negative string length");
    }
    size_t total = 0;
    size_t ulen = (size_t)len;
    if (__builtin_add_overflow(sizeof(KodeStr), ulen + 1, &total)) {
        fatal_msg("kode: error: string too large");
    }
    KodeStr *s = (KodeStr *)calloc(1, total);
    if (!s) {
        fatal_msg("kode: error: out of memory");
    }
    atomic_init(&s->hdr.rc, 1);
    s->hdr.kind = KODE_KIND_STR;
    s->len = len;
    s->bytes[ulen] = '\0';
    bump_live(1);
    return s;
}

void kode_rt_init(void) {
#if defined(_WIN32)
    _setmode(_fileno(stdout), _O_BINARY);
    _setmode(_fileno(stderr), _O_BINARY);
#endif
    if (getenv("KODE_LEAK_CHECK") != NULL) {
        atomic_store_explicit(&g_count_live, true, memory_order_relaxed);
    }
}

void kode_rt_finish(void) {
    kode_rt_abi_0006();
    fflush(stdout);
    if (atomic_load_explicit(&g_count_live, memory_order_relaxed)) {
        int64_t live = atomic_load_explicit(&g_live, memory_order_relaxed);
        if (live != 0) {
            fprintf(stderr, "kode: memory leak: %lld object(s) were never freed\n",
                    (long long)live);
            exit(3);
        }
    }
}

void kode_retain(int64_t ptr) {
    if (ptr == 0) {
        return;
    }
    KodeHeader *h = (KodeHeader *)(uintptr_t)ptr;
    int64_t cur = atomic_load_explicit(&h->rc, memory_order_relaxed);
    if (cur < 0) {
        return;
    }
    atomic_fetch_add_explicit(&h->rc, 1, memory_order_relaxed);
}

void kode_release(int64_t ptr) {
    if (ptr == 0) {
        return;
    }
    KodeHeader *h = (KodeHeader *)(uintptr_t)ptr;
    int64_t cur = atomic_load_explicit(&h->rc, memory_order_relaxed);
    if (cur < 0) {
        return;
    }
    if (atomic_fetch_sub_explicit(&h->rc, 1, memory_order_release) == 1) {
        atomic_thread_fence(memory_order_acquire);
        bump_live(-1);
        free(h);
    }
}

void kode_print_str(int64_t ptr) {
    if (ptr == 0) {
        return;
    }
    const KodeStr *s = (const KodeStr *)(uintptr_t)ptr;
    if (s->len > 0) {
        fwrite(s->bytes, 1, (size_t)s->len, stdout);
    }
}

void kode_print_int(int64_t v) {
    printf("%lld", (long long)v);
}

void kode_print_bool(int64_t v) {
    fputs(v != 0 ? "true" : "false", stdout);
}

void kode_print_sep(void) {
    fputc(' ', stdout);
}

void kode_print_nl(void) {
    fputc('\n', stdout);
}

void kode_stderr_str(int64_t ptr) {
    if (ptr == 0) {
        return;
    }
    const KodeStr *s = (const KodeStr *)(uintptr_t)ptr;
    if (s->len > 0) {
        fwrite(s->bytes, 1, (size_t)s->len, stderr);
    }
}

void kode_stderr_int(int64_t v) {
    fprintf(stderr, "%lld", (long long)v);
}

void kode_stderr_bool(int64_t v) {
    fputs(v != 0 ? "true" : "false", stderr);
}

void kode_stderr_sep(void) {
    fputc(' ', stderr);
}

void kode_stderr_nl(void) {
    fputc('\n', stderr);
}

void kode_exit(int64_t code) {
    fflush(stdout);
    fflush(stderr);
    exit((int)code);
}

void kode_div_zero(void) {
    fatal_msg("kode: error: division by zero");
}

void kode_int_overflow_div(void) {
    fatal_msg("kode: error: integer overflow in `/`\n  hint: guard against INT_MIN / -1");
}

int64_t kode_int_add_checked(int64_t a, int64_t b) {
    int64_t r = 0;
    if (__builtin_add_overflow(a, b, &r)) {
        fatal_msg("kode: error: integer overflow in `+`\n  hint: use wrapping_add or saturating_add");
    }
    return r;
}

int64_t kode_int_sub_checked(int64_t a, int64_t b) {
    int64_t r = 0;
    if (__builtin_sub_overflow(a, b, &r)) {
        fatal_msg("kode: error: integer overflow in `-`\n  hint: use wrapping_sub or saturating_sub");
    }
    return r;
}

int64_t kode_int_mul_checked(int64_t a, int64_t b) {
    int64_t r = 0;
    if (__builtin_mul_overflow(a, b, &r)) {
        fatal_msg("kode: error: integer overflow in `*`\n  hint: use wrapping_mul or saturating_mul");
    }
    return r;
}

int64_t kode_int_neg_checked(int64_t a) {
    if (a == INT64_MIN) {
        fatal_msg("kode: error: integer overflow in unary `-`\n  hint: use wrapping_neg or saturating_neg");
    }
    return -a;
}

int64_t kode_int_to_str(int64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "%lld", (long long)v);
    if (n < 0) {
        fatal_msg("kode: error: int formatting failed");
    }
    KodeStr *s = alloc_str((int64_t)n);
    memcpy(s->bytes, buf, (size_t)n);
    return (int64_t)(uintptr_t)s;
}

int64_t kode_bool_to_str(int64_t v) {
    const char *lit = (v != 0) ? "true" : "false";
    int64_t n = (v != 0) ? 4 : 5;
    KodeStr *s = alloc_str(n);
    memcpy(s->bytes, lit, (size_t)n);
    return (int64_t)(uintptr_t)s;
}

int64_t kode_str_concat(int64_t a_ptr, int64_t b_ptr) {
    const KodeStr *a = (const KodeStr *)(uintptr_t)a_ptr;
    const KodeStr *b = (const KodeStr *)(uintptr_t)b_ptr;
    int64_t alen = a ? a->len : 0;
    int64_t blen = b ? b->len : 0;
    int64_t total = 0;
    if (__builtin_add_overflow(alen, blen, &total)) {
        fatal_msg("kode: error: string too large");
    }
    KodeStr *out = alloc_str(total);
    if (alen > 0) {
        memcpy(out->bytes, a->bytes, (size_t)alen);
    }
    if (blen > 0) {
        memcpy(out->bytes + alen, b->bytes, (size_t)blen);
    }
    return (int64_t)(uintptr_t)out;
}

int64_t kode_str_eq(int64_t a_ptr, int64_t b_ptr) {
    if (a_ptr == b_ptr) {
        return 1;
    }
    const KodeStr *a = (const KodeStr *)(uintptr_t)a_ptr;
    const KodeStr *b = (const KodeStr *)(uintptr_t)b_ptr;
    if (!a || !b || a->len != b->len) {
        return 0;
    }
    return memcmp(a->bytes, b->bytes, (size_t)a->len) == 0 ? 1 : 0;
}

int64_t kode_str_len(int64_t ptr) {
    const KodeStr *s = (const KodeStr *)(uintptr_t)ptr;
    if (!s || s->len <= 0) {
        return 0;
    }
    int64_t chars = 0;
    for (int64_t i = 0; i < s->len; i++) {
        if (((uint8_t)s->bytes[i] & 0xC0u) != 0x80u) {
            chars++;
        }
    }
    return chars;
}

int64_t kode_str_cstr(int64_t ptr) {
    const KodeStr *s = (const KodeStr *)(uintptr_t)ptr;
    size_t len = s ? (size_t)s->len : 0;
    char *p = (char *)malloc(len + 1);
    if (!p) {
        fatal_msg("kode: error: out of memory while copying a string for C");
    }
    if (len > 0) {
        memcpy(p, s->bytes, len);
    }
    p[len] = '\0';
    return (int64_t)(uintptr_t)p;
}

void kode_cstr_free(int64_t ptr) {
    if (ptr != 0) {
        free((void *)(uintptr_t)ptr);
    }
}

