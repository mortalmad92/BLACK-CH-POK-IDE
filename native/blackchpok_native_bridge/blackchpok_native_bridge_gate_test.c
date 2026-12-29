/* First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
 * BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-BRIDGE; STATE=TEST_CANDIDATE
 * PURPOSE: Exercise actual bc_open rejection before native initialization.
 * HANDOFF: docs/blackchpok_handoff.md
 * Explicit synthetic test executable only; never linked into the product DLL.
 * Build against the same independently reviewed headers and archives. */
#include "llama.h"
#include "ggml-backend.h"
#ifdef BC_ENABLE_CPU_MOE
#include "ggml-cpu.h"
#endif
#include <stdlib.h>
#include <stdio.h>

static size_t blackchpok_test_registered;
static unsigned blackchpok_test_cpu_queries;

static size_t blackchpok_test_reg_count(void) {
    return blackchpok_test_registered;
}
static ggml_backend_dev_t blackchpok_test_dev_by_type(enum ggml_backend_dev_type type) {
    if (type != GGML_BACKEND_DEVICE_TYPE_CPU) abort();
    ++blackchpok_test_cpu_queries;
    return NULL;
}
static void blackchpok_test_forbidden_init(void) {
    /* A regression must fail before any actual initialization/model load. */
    abort();
}

/* Headers above supply the exact upstream types. Redirect only these three
 * calls inside the included first-party translation unit; the shipped
 * bridge and external archives remain unchanged. */
#define ggml_backend_reg_count blackchpok_test_reg_count
#define ggml_backend_dev_by_type blackchpok_test_dev_by_type
#define llama_backend_init blackchpok_test_forbidden_init
#include "blackchpok_native_bridge.c"
#undef llama_backend_init
#undef ggml_backend_dev_by_type
#undef ggml_backend_reg_count

int main(void) {
    blackchpok_test_registered = 0;
    if (bc_open("synthetic", "unused", 512, 0, 0, 0, 1, false, 0, false, 1) != NULL ||
        blackchpok_test_cpu_queries != 0) return 1;
    blackchpok_test_registered = 1;
    if (bc_open("synthetic", "unused", 512, 0, 0, 0, 1, false, 0, false, 1) != NULL ||
        blackchpok_test_cpu_queries != 1) return 2;
    puts("BLACKCHPOK_V5_STATIC_BACKEND_NEGATIVE_GATE_OK");
    return 0;
}
