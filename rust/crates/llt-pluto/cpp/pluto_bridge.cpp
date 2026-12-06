#include "pluto_bridge.h"

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <string>
#include <string_view>
#include <vector>

#include "lua.h"
#include "lauxlib.h"
#include "lualib.h"

namespace {

constexpr int32_t HOST_OP_LOG = 0;
constexpr int32_t HOST_OP_GET_FEATURE = 1;
constexpr int32_t HOST_OP_SET_FEATURE = 2;
constexpr int32_t HOST_OP_RUN_ACTION = 3;
constexpr int32_t HOST_OP_NOTIFY = 4;
constexpr int32_t HOST_OP_VERSION = 5;
constexpr int32_t HOST_OP_SLEEP = 6;
constexpr int32_t HOST_OP_PRINT = 7;

constexpr int HOOK_INTERVAL = 2000;
constexpr size_t HOST_OUT_CAP = 65536;

constexpr const char* REGISTRY_VM_KEY = "llt_pluto_vm_ptr";
constexpr const char* REGISTRY_SAFE_MODS_KEY = "llt_pluto_safe_mods";

} // namespace

struct LltPlutoVm {
    lua_State* L = nullptr;
    LltHostCallback host_cb = nullptr;
    void* user_data = nullptr;
    uint64_t timeout_ms = 5000;
    uint64_t max_instructions = 2'000'000;
    uint64_t instruction_count = 0;
    size_t memory_used = 0;
    size_t memory_limit = 64 * 1024 * 1024;
    bool timed_out = false;
    std::chrono::steady_clock::time_point deadline{};
};

namespace {

void* bounded_lua_alloc(void* ud, void* ptr, size_t osize, size_t nsize) {
    auto* vm = static_cast<LltPlutoVm*>(ud);
    if (nsize == 0) {
        if (ptr && vm) {
            vm->memory_used = (vm->memory_used >= osize) ? (vm->memory_used - osize) : 0;
        }
        std::free(ptr);
        return nullptr;
    }

    const size_t old_bytes = ptr ? osize : 0;
    if (vm && nsize > old_bytes) {
        const size_t delta = nsize - old_bytes;
        if (delta > vm->memory_limit || vm->memory_used > vm->memory_limit - delta) {
            return nullptr;
        }
    }

    void* next = std::realloc(ptr, nsize);
    if (next && vm) {
        if (nsize >= old_bytes) {
            vm->memory_used += (nsize - old_bytes);
        } else {
            const size_t freed = old_bytes - nsize;
            vm->memory_used = (vm->memory_used >= freed) ? (vm->memory_used - freed) : 0;
        }
    }
    return next;
}

LltPlutoVm* get_vm(lua_State* L) {
    lua_getfield(L, LUA_REGISTRYINDEX, REGISTRY_VM_KEY);
    auto* vm = static_cast<LltPlutoVm*>(lua_touserdata(L, -1));
    lua_pop(L, 1);
    return vm;
}

void write_out(const std::string_view src, char* buf, size_t cap, size_t* out_len) {
    if (!buf || cap == 0) {
        if (out_len) *out_len = 0;
        return;
    }
    const size_t n = std::min(src.size(), cap - 1);
    if (n > 0) {
        std::memcpy(buf, src.data(), n);
    }
    buf[n] = '\0';
    if (out_len) {
        *out_len = n;
    }
}

void execution_guard_hook(lua_State* L, lua_Debug* /*ar*/) {
    auto* vm = get_vm(L);
    if (!vm) return;

    vm->instruction_count += HOOK_INTERVAL;
    if (vm->max_instructions > 0 && vm->instruction_count > vm->max_instructions) {
        vm->timed_out = true;
        luaL_error(L, "script exceeded maximum instruction limit");
    }
    if (vm->timeout_ms > 0 && std::chrono::steady_clock::now() >= vm->deadline) {
        vm->timed_out = true;
        luaL_error(L, "script exceeded execution time limit");
    }
}

int invoke_host(
    lua_State* L,
    int32_t op,
    std::string_view arg1,
    std::string_view arg2,
    bool push_result
) {
    auto* vm = get_vm(L);
    if (!vm || !vm->host_cb) {
        return luaL_error(L, "host bridge is unavailable");
    }

    std::vector<char> out_buf(HOST_OUT_CAP, '\0');
    size_t out_len = 0;
    const int32_t rc = vm->host_cb(
        vm->user_data,
        op,
        arg1.data(),
        arg1.size(),
        arg2.data(),
        arg2.size(),
        out_buf.data(),
        out_buf.size(),
        &out_len
    );
    if (out_len >= out_buf.size()) {
        out_len = out_buf.size() - 1;
    }

    if (rc != 0) {
        std::string err_msg(out_buf.data(), out_len);
        return luaL_error(L, "%s", err_msg.c_str());
    }

    if (push_result) {
        lua_pushlstring(L, out_buf.data(), out_len);
        return 1;
    }
    return 0;
}

int llt_print(lua_State* L) {
    const int n = lua_gettop(L);
    std::string line;
    for (int i = 1; i <= n; ++i) {
        size_t len = 0;
        const char* s = luaL_tolstring(L, i, &len);
        if (i > 1) {
            line.push_back('\t');
        }
        if (s && len > 0) {
            line.append(s, len);
        }
        lua_pop(L, 1);
    }
    return invoke_host(L, HOST_OP_PRINT, line, {}, false);
}

int llt_api_log(lua_State* L) {
    size_t len = 0;
    const char* s = luaL_checklstring(L, 1, &len);
    return invoke_host(L, HOST_OP_LOG, std::string_view(s, len), {}, false);
}

int llt_api_get_feature(lua_State* L) {
    size_t len = 0;
    const char* name = luaL_checklstring(L, 1, &len);
    return invoke_host(L, HOST_OP_GET_FEATURE, std::string_view(name, len), {}, true);
}

int llt_api_set_feature(lua_State* L) {
    size_t name_len = 0;
    const char* name = luaL_checklstring(L, 1, &name_len);
    size_t val_len = 0;
    const char* val = luaL_checklstring(L, 2, &val_len);
    return invoke_host(
        L,
        HOST_OP_SET_FEATURE,
        std::string_view(name, name_len),
        std::string_view(val, val_len),
        false
    );
}

int llt_api_run_action(lua_State* L) {
    size_t len = 0;
    const char* name = luaL_checklstring(L, 1, &len);
    return invoke_host(L, HOST_OP_RUN_ACTION, std::string_view(name, len), {}, false);
}

int llt_api_notify(lua_State* L) {
    size_t title_len = 0;
    const char* title = luaL_checklstring(L, 1, &title_len);
    size_t body_len = 0;
    const char* body = luaL_optlstring(L, 2, "", &body_len);
    return invoke_host(
        L,
        HOST_OP_NOTIFY,
        std::string_view(title, title_len),
        std::string_view(body, body_len),
        false
    );
}

int llt_api_version(lua_State* L) {
    return invoke_host(L, HOST_OP_VERSION, {}, {}, true);
}

int llt_api_sleep(lua_State* L) {
    const lua_Integer ms = luaL_checkinteger(L, 1);
    if (ms < 0) {
        return luaL_error(L, "sleep duration must be non-negative");
    }
    const std::string s = std::to_string(ms);
    return invoke_host(L, HOST_OP_SLEEP, s, {}, false);
}

/*
 * Sandboxed `require` that only resolves safe built-in Pluto/Lua libraries
 * (both "json" and "pluto:json" forms). Rejects filesystem, network, ffi, debug, os, io.
 */
int llt_sandbox_require(lua_State* L) {
    size_t len = 0;
    const char* raw = luaL_checklstring(L, 1, &len);
    std::string_view name(raw, len);
    if (name.rfind("pluto:", 0) == 0) {
        name.remove_prefix(6);
    }

    lua_getfield(L, LUA_REGISTRYINDEX, REGISTRY_SAFE_MODS_KEY);
    lua_pushlstring(L, name.data(), name.size());
    lua_rawget(L, -2);
    if (lua_isnil(L, -1)) {
        lua_pop(L, 2);
        std::string mod_name(raw, len);
        return luaL_error(L, "module '%s' is not permitted in the LLT sandbox", mod_name.c_str());
    }
    lua_remove(L, -2);
    return 1;
}

void register_safe_lib(lua_State* L, const char* name, lua_CFunction openf, int set_global) {
    luaL_requiref(L, name, openf, set_global);
    // Store reference inside REGISTRY_SAFE_MODS_KEY[name]
    lua_getfield(L, LUA_REGISTRYINDEX, REGISTRY_SAFE_MODS_KEY);
    lua_pushvalue(L, -2);
    lua_setfield(L, -2, name);
    lua_pop(L, 2);
}

void install_sandbox_libs(lua_State* L) {
    // Create safe module lookup table in registry
    lua_newtable(L);
    lua_setfield(L, LUA_REGISTRYINDEX, REGISTRY_SAFE_MODS_KEY);

    // Base library
    luaL_requiref(L, LUA_GNAME, luaopen_base, 1);
    lua_pop(L, 1);

    // Strip unsafe base globals
    static constexpr const char* BLOCKED_BASE_GLOBALS[] = {
        "dofile",
        "loadfile",
        "load",
        "collectgarbage",
    };
    for (const char* name : BLOCKED_BASE_GLOBALS) {
        lua_pushnil(L);
        lua_setglobal(L, name);
    }

    // Override `print` and install sandboxed `require`
    lua_pushcfunction(L, llt_print);
    lua_setglobal(L, "print");
    lua_pushcfunction(L, llt_sandbox_require);
    lua_setglobal(L, "require");

    // Safe Lua standard libraries (available as globals + via require)
    register_safe_lib(L, LUA_COLIBNAME, luaopen_coroutine, 1);
    register_safe_lib(L, LUA_MATHLIBNAME, luaopen_math, 1);
    register_safe_lib(L, LUA_STRLIBNAME, luaopen_string, 1);
    register_safe_lib(L, LUA_TABLIBNAME, luaopen_table, 1);
    register_safe_lib(L, LUA_UTF8LIBNAME, luaopen_utf8, 1);

    // Safe Pluto libraries (available via require("pluto:<name>") or require("<name>"),
    // without clobbering Lua base globals such as `assert`).
    register_safe_lib(L, PLUTO_CRYPTOLIBNAME, luaopen_crypto, 0);
    register_safe_lib(L, PLUTO_JSONLIBNAME, luaopen_json, 0);
    register_safe_lib(L, PLUTO_BASE32LIBNAME, luaopen_base32, 0);
    register_safe_lib(L, PLUTO_BASE64LIBNAME, luaopen_base64, 0);
    register_safe_lib(L, PLUTO_ASSERTLIBNAME, luaopen_assert, 0);
    register_safe_lib(L, PLUTO_VECTOR3LIBNAME, luaopen_vector3, 0);
    register_safe_lib(L, PLUTO_URLLIBNAME, luaopen_url, 0);
    register_safe_lib(L, PLUTO_BIGINTLIBNAME, luaopen_bigint, 0);
    register_safe_lib(L, PLUTO_XMLLIBNAME, luaopen_xml, 0);
    register_safe_lib(L, PLUTO_REGEXLIBNAME, luaopen_regex, 0);
    register_safe_lib(L, PLUTO_BUFFERLIBNAME, luaopen_buffer, 0);

    // Filtered `os` table: ONLY clock, time, date, difftime (NO execute/remove/rename/getenv/exit/tmpname)
    luaL_requiref(L, "__full_os_tmp", luaopen_os, 0);
    lua_newtable(L);
    static constexpr const char* SAFE_OS_FUNCS[] = {"clock", "time", "date", "difftime"};
    for (const char* fn : SAFE_OS_FUNCS) {
        lua_getfield(L, -2, fn);
        lua_setfield(L, -2, fn);
    }
    lua_pushvalue(L, -1);
    lua_setglobal(L, "os");
    lua_getfield(L, LUA_REGISTRYINDEX, REGISTRY_SAFE_MODS_KEY);
    lua_pushvalue(L, -2);
    lua_setfield(L, -2, "os");
    lua_pop(L, 3);

    // Clear temporary loaded entry
    luaL_getsubtable(L, LUA_REGISTRYINDEX, LUA_LOADED_TABLE);
    lua_pushnil(L);
    lua_setfield(L, -2, "__full_os_tmp");
    lua_pop(L, 1);

    // Install `llt` host API table
    static const luaL_Reg LLT_FUNCS[] = {
        {"log", llt_api_log},
        {"get_feature", llt_api_get_feature},
        {"set_feature", llt_api_set_feature},
        {"run_action", llt_api_run_action},
        {"notify", llt_api_notify},
        {"version", llt_api_version},
        {"sleep", llt_api_sleep},
        {nullptr, nullptr}
    };
    lua_newtable(L);
    luaL_setfuncs(L, LLT_FUNCS, 0);
    lua_pushvalue(L, -1);
    lua_setglobal(L, "llt");
    lua_getfield(L, LUA_REGISTRYINDEX, REGISTRY_SAFE_MODS_KEY);
    lua_pushvalue(L, -2);
    lua_setfield(L, -2, "llt");
    lua_pop(L, 2);
}

void arm_limits(LltPlutoVm* vm) {
    vm->instruction_count = 0;
    vm->timed_out = false;
    vm->deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(vm->timeout_ms);
    lua_sethook(vm->L, execution_guard_hook, LUA_MASKCOUNT, HOOK_INTERVAL);
}

LltPlutoStatus classify_pcall_status(LltPlutoVm* vm, int status) {
    if (status == LUA_OK) return LLT_PLUTO_OK;
    if (vm->timed_out) return LLT_PLUTO_ERR_TIMEOUT;
    if (status == LUA_ERRMEM) return LLT_PLUTO_ERR_MEMORY;
    return LLT_PLUTO_ERR_RUNTIME;
}

} // namespace

extern "C" {

LltPlutoVm* llt_pluto_new(
    LltHostCallback host_cb,
    void* user_data,
    uint64_t timeout_ms,
    uint64_t max_instructions
) {
    try {
        auto* vm = new LltPlutoVm();
        vm->host_cb = host_cb;
        vm->user_data = user_data;
        vm->timeout_ms = timeout_ms;
        vm->max_instructions = max_instructions;

        vm->L = lua_newstate(bounded_lua_alloc, vm, luaL_makeseed(nullptr));
        if (!vm->L) {
            delete vm;
            return nullptr;
        }

        lua_pushlightuserdata(vm->L, vm);
        lua_setfield(vm->L, LUA_REGISTRYINDEX, REGISTRY_VM_KEY);

        install_sandbox_libs(vm->L);
        return vm;
    } catch (...) {
        return nullptr;
    }
}

void llt_pluto_free(LltPlutoVm* vm) {
    if (!vm) return;
    try {
        if (vm->L) {
            lua_close(vm->L);
            vm->L = nullptr;
        }
        delete vm;
    } catch (...) {
        // Never allow C++ exceptions to cross extern "C"
    }
}

void llt_pluto_reset_limits(
    LltPlutoVm* vm,
    uint64_t timeout_ms,
    uint64_t max_instructions
) {
    if (!vm) return;
    vm->timeout_ms = timeout_ms;
    vm->max_instructions = max_instructions;
}

LltPlutoStatus llt_pluto_eval(
    LltPlutoVm* vm,
    const char* chunk_name,
    size_t chunk_name_len,
    const char* source,
    size_t source_len,
    char* result_buf,
    size_t result_cap,
    size_t* result_len
) {
    if (!vm || !vm->L || !source) {
        write_out("invalid vm or source pointer", result_buf, result_cap, result_len);
        return LLT_PLUTO_ERR_INTERNAL;
    }

    try {
        lua_State* L = vm->L;
        const int base_top = lua_gettop(L);
        const std::string name_str = (chunk_name && chunk_name_len > 0)
            ? std::string(chunk_name, chunk_name_len)
            : std::string("=script");

        // Text-only mode ("t") rejects binary bytecode even if compile flag were lifted.
        const int load_status = luaL_loadbufferx(L, source, source_len, name_str.c_str(), "t");
        if (load_status != LUA_OK) {
            size_t err_len = 0;
            const char* err = lua_tolstring(L, -1, &err_len);
            write_out(err ? std::string_view(err, err_len) : "syntax error", result_buf, result_cap, result_len);
            lua_settop(L, base_top);
            return (load_status == LUA_ERRMEM) ? LLT_PLUTO_ERR_MEMORY : LLT_PLUTO_ERR_COMPILE;
        }

        arm_limits(vm);
        const int run_status = lua_pcall(L, 0, 1, 0);
        lua_sethook(L, nullptr, 0, 0);

        if (run_status != LUA_OK) {
            size_t err_len = 0;
            const char* err = lua_tolstring(L, -1, &err_len);
            write_out(err ? std::string_view(err, err_len) : "runtime error", result_buf, result_cap, result_len);
            lua_settop(L, base_top);
            return classify_pcall_status(vm, run_status);
        }

        if (!lua_isnil(L, -1)) {
            size_t val_len = 0;
            const char* val = luaL_tolstring(L, -1, &val_len);
            write_out(val ? std::string_view(val, val_len) : "", result_buf, result_cap, result_len);
        } else {
            write_out("", result_buf, result_cap, result_len);
        }

        lua_settop(L, base_top);
        return LLT_PLUTO_OK;
    } catch (const std::exception& ex) {
        write_out(ex.what(), result_buf, result_cap, result_len);
        return LLT_PLUTO_ERR_INTERNAL;
    } catch (...) {
        write_out("unhandled C++ exception in Pluto runtime", result_buf, result_cap, result_len);
        return LLT_PLUTO_ERR_INTERNAL;
    }
}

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
) {
    if (called) *called = 0;
    if (!vm || !vm->L || !func_name || func_name_len == 0) {
        write_out("invalid vm or function name", result_buf, result_cap, result_len);
        return LLT_PLUTO_ERR_INTERNAL;
    }

    try {
        lua_State* L = vm->L;
        const int base_top = lua_gettop(L);
        const std::string fn(func_name, func_name_len);

        lua_getglobal(L, fn.c_str());
        if (lua_isnil(L, -1)) {
            lua_settop(L, base_top);
            write_out("", result_buf, result_cap, result_len);
            return LLT_PLUTO_OK;
        }
        if (!lua_isfunction(L, -1)) {
            lua_settop(L, base_top);
            write_out("global is not callable", result_buf, result_cap, result_len);
            return LLT_PLUTO_ERR_RUNTIME;
        }

        int nargs = 0;
        if (has_arg1) {
            lua_pushlstring(L, arg1 ? arg1 : "", arg1_len);
            ++nargs;
        }
        if (has_arg2) {
            lua_pushlstring(L, arg2 ? arg2 : "", arg2_len);
            ++nargs;
        }

        if (called) *called = 1;
        arm_limits(vm);
        const int run_status = lua_pcall(L, nargs, 1, 0);
        lua_sethook(L, nullptr, 0, 0);

        if (run_status != LUA_OK) {
            size_t err_len = 0;
            const char* err = lua_tolstring(L, -1, &err_len);
            write_out(err ? std::string_view(err, err_len) : "runtime error", result_buf, result_cap, result_len);
            lua_settop(L, base_top);
            return classify_pcall_status(vm, run_status);
        }

        if (!lua_isnil(L, -1)) {
            size_t val_len = 0;
            const char* val = luaL_tolstring(L, -1, &val_len);
            write_out(val ? std::string_view(val, val_len) : "", result_buf, result_cap, result_len);
        } else {
            write_out("", result_buf, result_cap, result_len);
        }

        lua_settop(L, base_top);
        return LLT_PLUTO_OK;
    } catch (const std::exception& ex) {
        write_out(ex.what(), result_buf, result_cap, result_len);
        return LLT_PLUTO_ERR_INTERNAL;
    } catch (...) {
        write_out("unhandled C++ exception in Pluto runtime", result_buf, result_cap, result_len);
        return LLT_PLUTO_ERR_INTERNAL;
    }
}

const char* llt_pluto_version(void) {
    return PLUTO_VERSION;
}

} // extern "C"
