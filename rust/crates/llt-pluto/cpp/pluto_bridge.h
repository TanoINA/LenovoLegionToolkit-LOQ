#ifndef LLT_PLUTO_BRIDGE_H
#define LLT_PLUTO_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct LltPlutoVm LltPlutoVm;

typedef enum LltPlutoStatus {
    LLT_PLUTO_OK = 0,
    LLT_PLUTO_ERR_COMPILE = 1,
    LLT_PLUTO_ERR_RUNTIME = 2,
    LLT_PLUTO_ERR_TIMEOUT = 3,
    LLT_PLUTO_ERR_MEMORY = 4,
    LLT_PLUTO_ERR_INTERNAL = 5
} LltPlutoStatus;

/*
 * Host callback signature invoked from Pluto `llt.*` APIs into Rust.
 * - `op`: operation code (0=log, 1=get_feature, 2=set_feature, 3=run_action, 4=notify, 5=version, 6=sleep)
 * - `arg1`/`arg1_len`, `arg2`/`arg2_len`: UTF-8 string inputs
 * - `out_buf`/`out_cap`/`out_len`: caller-allocated buffer for UTF-8 result or error message
 * Returns 0 on success, non-zero on error (with error text written to `out_buf`).
 */
typedef int32_t (*LltHostCallback)(
    void* user_data,
    int32_t op,
    const char* arg1,
    size_t arg1_len,
    const char* arg2,
    size_t arg2_len,
    char* out_buf,
    size_t out_cap,
    size_t* out_len
);

LltPlutoVm* llt_pluto_new(
    LltHostCallback host_cb,
    void* user_data,
    uint64_t timeout_ms,
    uint64_t max_instructions
);

void llt_pluto_free(LltPlutoVm* vm);

void llt_pluto_reset_limits(
    LltPlutoVm* vm,
    uint64_t timeout_ms,
    uint64_t max_instructions
);

/*
 * Evaluates a Pluto source chunk.
 * On return, `result_buf` receives the stringified return value (if any) on OK,
 * or the error message on error.
 */
LltPlutoStatus llt_pluto_eval(
    LltPlutoVm* vm,
    const char* chunk_name,
    size_t chunk_name_len,
    const char* source,
    size_t source_len,
    char* result_buf,
    size_t result_cap,
    size_t* result_len
);

/*
 * Calls a global Pluto function by name with 0..2 optional UTF-8 string arguments.
 * If the global is nil, returns LLT_PLUTO_OK with *called = 0.
 */
LltPlutoStatus llt_pluto_call_global(
    LltPlutoVm* vm,
    const char* func_name,
    size_t func_name_len,
    const char* arg1,
    size_t arg1_len,
    int32_t has_arg1,
    const char* arg2,
    size_t arg2_len,
    int32_t has_arg2,
    int32_t* called,
    char* result_buf,
    size_t result_cap,
    size_t* result_len
);

const char* llt_pluto_version(void);

#ifdef __cplusplus
}
#endif

#endif /* LLT_PLUTO_BRIDGE_H */
