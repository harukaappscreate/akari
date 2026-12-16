/*
 * Akari native layer — text generation on top of llama.cpp's C API.
 * Copyright (c) 2026 haruka_apps — MIT License
 */
#define _POSIX_C_SOURCE 200809L
#include "akari_native.h"

#include "llama.h"
#include "ggml-backend.h"

#include <stdatomic.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#ifndef AKN_BACKEND
#define AKN_BACKEND "cpu"
#endif

struct akn_engine {
    struct llama_model         *model;
    struct llama_context       *ctx;
    const struct llama_vocab   *vocab;
    struct llama_batch_ext     *batch;
    int32_t                     n_ctx;
    int32_t                     n_batch;
    /* prefix cache: tokens currently held in the context memory (sequence 0) */
    llama_token                *cache;
    int32_t                     n_cache;
    atomic_int                  cancel;
};

static int g_log_level = 1;

static void akn_log_cb(enum ggml_log_level level, const char *text, void *user) {
    (void) user;
    int want;
    switch (level) {
        case GGML_LOG_LEVEL_ERROR: want = 0; break;
        case GGML_LOG_LEVEL_WARN:  want = 1; break;
        case GGML_LOG_LEVEL_INFO:  want = 2; break;
        default:                   want = 3; break;
    }
    if (want <= g_log_level) {
        fputs(text, stderr);
    }
}

int32_t akn_abi_version(void) { return AKN_ABI_VERSION; }
const char *akn_backend_name(void) { return AKN_BACKEND; }
const char *akn_llama_version(void) { return llama_version(); }

void akn_init(int32_t log_level) {
    g_log_level = log_level;
    llama_log_set(akn_log_cb, NULL);
    llama_backend_init();
}

static double now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double) ts.tv_sec * 1000.0 + (double) ts.tv_nsec / 1.0e6;
}

static void set_err(char *err, size_t len, const char *msg) {
    if (err && len > 0) {
        snprintf(err, len, "%s", msg);
    }
}

struct progress_bridge {
    akn_progress_cb cb;
    void *user;
};

static bool progress_tramp(float p, void *user) {
    struct progress_bridge *b = (struct progress_bridge *) user;
    if (b->cb == NULL) return true;
    return b->cb(p, b->user) != 0;
}

akn_engine *akn_load(const akn_load_params *params, akn_progress_cb cb, void *user,
                     char *err, size_t err_len) {
    if (params == NULL || params->model_path == NULL) {
        set_err(err, err_len, "model_path is required");
        return NULL;
    }

    struct progress_bridge bridge = { cb, user };

    struct llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = params->n_gpu_layers;
    mp.progress_callback = progress_tramp;
    mp.progress_callback_user_data = &bridge;

    struct llama_model *model = llama_model_load_from_file(params->model_path, mp);
    if (model == NULL) {
        set_err(err, err_len, "failed to load the model file");
        return NULL;
    }

    struct llama_context_params cp = llama_context_default_params();
    cp.n_ctx    = params->n_ctx   > 0 ? (uint32_t) params->n_ctx   : 32768u;
    cp.n_batch  = params->n_batch > 0 ? (uint32_t) params->n_batch : 2048u;
    cp.n_ubatch = cp.n_batch > 512u ? 512u : cp.n_batch;
    cp.n_seq_max = 1;
    cp.no_perf = false;
    if (params->flash_attn < 0)       cp.flash_attn_type = LLAMA_FLASH_ATTN_TYPE_AUTO;
    else if (params->flash_attn == 0) cp.flash_attn_type = LLAMA_FLASH_ATTN_TYPE_DISABLED;
    else                              cp.flash_attn_type = LLAMA_FLASH_ATTN_TYPE_ENABLED;

    int32_t threads = params->n_threads;
    if (threads <= 0) {
        long n = sysconf(_SC_NPROCESSORS_ONLN);
        threads = n > 1 ? (int32_t) (n > 16 ? 16 : n) : 1;
    }
    cp.n_threads       = threads;
    cp.n_threads_batch = threads;

    struct llama_context *ctx = llama_init_from_model(model, cp);
    if (ctx == NULL) {
        llama_model_free(model);
        set_err(err, err_len, "failed to create the inference context (not enough memory?)");
        return NULL;
    }

    akn_engine *e = (akn_engine *) calloc(1, sizeof(akn_engine));
    if (e == NULL) {
        llama_free(ctx);
        llama_model_free(model);
        set_err(err, err_len, "out of memory");
        return NULL;
    }
    e->model   = model;
    e->ctx     = ctx;
    e->vocab   = llama_model_get_vocab(model);
    e->n_ctx   = (int32_t) llama_n_ctx(ctx);
    e->n_batch = (int32_t) cp.n_batch;
    e->batch   = llama_batch_ext_init(ctx);
    e->cache   = (llama_token *) malloc(sizeof(llama_token) * (size_t) e->n_ctx);
    e->n_cache = 0;
    atomic_init(&e->cancel, 0);

    if (e->batch == NULL || e->cache == NULL) {
        akn_free(e);
        set_err(err, err_len, "out of memory");
        return NULL;
    }
    return e;
}

void akn_free(akn_engine *e) {
    if (e == NULL) return;
    if (e->batch) llama_batch_ext_free(e->batch);
    if (e->ctx)   llama_free(e->ctx);
    if (e->model) llama_model_free(e->model);
    free(e->cache);
    free(e);
}

static void json_escape(const char *src, char *dst, size_t len) {
    size_t j = 0;
    for (size_t i = 0; src[i] != '\0' && j + 7 < len; i++) {
        unsigned char c = (unsigned char) src[i];
        if (c == '"' || c == '\\') {
            dst[j++] = '\\';
            dst[j++] = (char) c;
        } else if (c < 0x20) {
            j += (size_t) snprintf(dst + j, len - j, "\\u%04x", c);
        } else {
            dst[j++] = (char) c;
        }
    }
    dst[j] = '\0';
}

int32_t akn_info_json(akn_engine *e, char *buf, size_t len) {
    if (e == NULL || buf == NULL) return -1;
    char desc[256] = { 0 };
    char desc_esc[600] = { 0 };
    char name[256] = { 0 };
    char name_esc[600] = { 0 };
    llama_model_desc(e->model, desc, sizeof(desc));
    if (llama_model_meta_val_str(e->model, "general.name", name, sizeof(name)) < 0) {
        name[0] = '\0';
    }
    int gpu_devices = 0;
    for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
        if (ggml_backend_dev_type(ggml_backend_dev_get(i)) == GGML_BACKEND_DEVICE_TYPE_GPU) gpu_devices++;
    }
    json_escape(desc, desc_esc, sizeof(desc_esc));
    json_escape(name, name_esc, sizeof(name_esc));
    int n = snprintf(buf, len,
        "{\"name\":\"%s\",\"desc\":\"%s\",\"n_params\":%llu,\"size_bytes\":%llu,"
        "\"n_ctx\":%d,\"n_ctx_train\":%d,\"n_layer\":%d,\"backend\":\"%s\",\"gpu_devices\":%d}",
        name_esc, desc_esc,
        (unsigned long long) llama_model_n_params(e->model),
        (unsigned long long) llama_model_size(e->model),
        e->n_ctx, llama_model_n_ctx_train(e->model), llama_model_n_layer(e->model),
        AKN_BACKEND, gpu_devices);
    return (n < 0 || (size_t) n >= len) ? -1 : n;
}

int32_t akn_chat_template(akn_engine *e, char *buf, size_t len) {
    if (e == NULL) return -1;
    const char *tmpl = llama_model_chat_template(e->model, NULL);
    if (tmpl == NULL) return -1;
    size_t n = strlen(tmpl);
    if (buf != NULL && len > 0) {
        size_t c = n < len - 1 ? n : len - 1;
        memcpy(buf, tmpl, c);
        buf[c] = '\0';
    }
    return (int32_t) n;
}

/* Tokenizes text into a freshly allocated array. Returns count, or -1 on failure. */
static int32_t tokenize_alloc(akn_engine *e, const char *text, llama_token **out) {
    int32_t text_len = (int32_t) strlen(text);
    int32_t cap = text_len + 16;
    llama_token *toks = (llama_token *) malloc(sizeof(llama_token) * (size_t) cap);
    if (toks == NULL) return -1;
    int32_t n = llama_tokenize(e->vocab, text, text_len, toks, cap, false, true);
    if (n < 0 && n != INT32_MIN) {
        cap = -n;
        llama_token *bigger = (llama_token *) realloc(toks, sizeof(llama_token) * (size_t) cap);
        if (bigger == NULL) { free(toks); return -1; }
        toks = bigger;
        n = llama_tokenize(e->vocab, text, text_len, toks, cap, false, true);
    }
    if (n < 0) { free(toks); return -1; }
    *out = toks;
    return n;
}

int32_t akn_count_tokens(akn_engine *e, const char *text) {
    if (e == NULL || text == NULL) return -1;
    llama_token *toks = NULL;
    int32_t n = tokenize_alloc(e, text, &toks);
    free(toks);
    return n;
}

void akn_cancel(akn_engine *e) {
    if (e) atomic_store(&e->cancel, 1);
}

void akn_reset(akn_engine *e) {
    if (e == NULL) return;
    llama_memory_clear(llama_get_memory(e->ctx), true);
    e->n_cache = 0;
}

/* Feeds tokens[from..to) at positions from..to, logits only for the last one. */
static int process_range(akn_engine *e, const llama_token *tokens, int32_t from, int32_t to) {
    int32_t pos = from;
    while (pos < to) {
        int32_t chunk = to - pos;
        if (chunk > e->n_batch) chunk = e->n_batch;
        llama_batch_ext_clear(e->batch);
        for (int32_t i = 0; i < chunk; i++) {
            int32_t idx = llama_batch_ext_add_token(e->batch, 0, tokens[pos + i]);
            if (idx < 0) return -1;
            llama_pos p = pos + i;
            llama_batch_ext_set_pos(e->batch, idx, &p);
            if (pos + i == to - 1) {
                llama_batch_ext_set_output_logits(e->batch, idx, true);
            }
        }
        int32_t rc = llama_process(e->ctx, LLAMA_PROCESS_TYPE_DECODE, e->batch);
        if (rc != 0) return rc;
        memcpy(e->cache + pos, tokens + pos, sizeof(llama_token) * (size_t) chunk);
        e->n_cache = pos + chunk;
        pos += chunk;
        if (atomic_load(&e->cancel)) return 2;
    }
    return 0;
}

static struct llama_sampler *make_sampler(akn_engine *e, const akn_sample_params *sp) {
    struct llama_sampler_chain_params cp = llama_sampler_chain_default_params();
    struct llama_sampler *chain = llama_sampler_chain_init(cp);
    float rep  = sp->repeat_penalty > 0.0f ? sp->repeat_penalty : 1.0f;
    float pres = sp->presence_penalty;
    if (rep != 1.0f || pres != 0.0f) {
        llama_sampler_chain_add(chain, llama_sampler_init_penalties(
            llama_vocab_n_tokens(e->vocab), 256, rep, 0.0f, pres));
    }
    if (sp->temperature <= 0.0f) {
        llama_sampler_chain_add(chain, llama_sampler_init_greedy());
        return chain;
    }
    if (sp->top_k > 0)    llama_sampler_chain_add(chain, llama_sampler_init_top_k(sp->top_k));
    if (sp->top_p < 1.0f) llama_sampler_chain_add(chain, llama_sampler_init_top_p(sp->top_p, 1));
    if (sp->min_p > 0.0f) llama_sampler_chain_add(chain, llama_sampler_init_min_p(sp->min_p, 1));
    llama_sampler_chain_add(chain, llama_sampler_init_temp(sp->temperature));
    llama_sampler_chain_add(chain, llama_sampler_init_dist(sp->seed));
    return chain;
}

int32_t akn_generate(akn_engine *e, const char *prompt, const akn_sample_params *sp,
                     akn_token_cb cb, void *user, akn_gen_result *out) {
    akn_gen_result res;
    memset(&res, 0, sizeof(res));
    res.stop_reason = AKN_STOP_ERROR;
    if (e == NULL || prompt == NULL || sp == NULL) {
        if (out) *out = res;
        return -1;
    }
    atomic_store(&e->cancel, 0);

    llama_token *toks = NULL;
    int32_t n_prompt = tokenize_alloc(e, prompt, &toks);
    if (n_prompt <= 0) {
        free(toks);
        if (out) *out = res;
        return -1;
    }
    res.n_prompt = n_prompt;
    if (n_prompt >= e->n_ctx - 4) {
        free(toks);
        res.stop_reason = AKN_STOP_CTX_FULL;
        if (out) *out = res;
        return 0;
    }

    /* Reuse the longest common prefix with what is already in the context. */
    int32_t keep = 0;
    while (keep < e->n_cache && keep < n_prompt && e->cache[keep] == toks[keep]) keep++;
    if (keep >= n_prompt) keep = n_prompt - 1; /* we need logits for the last prompt token */
    llama_memory_t mem = llama_get_memory(e->ctx);
    if (keep < e->n_cache) {
        /* Hybrid / recurrent models cannot always drop a tail; start over in that case. */
        if (!llama_memory_seq_rm(mem, 0, keep, -1)) {
            llama_memory_clear(mem, true);
            keep = 0;
        }
        e->n_cache = keep;
    }
    res.n_reused = keep;

    double t0 = now_ms();
    int rc = process_range(e, toks, keep, n_prompt);
    double t1 = now_ms();
    res.prompt_ms = t1 - t0;
    free(toks);
    if (rc == 2) {
        res.stop_reason = AKN_STOP_CANCELLED;
        if (out) *out = res;
        return 0;
    }
    if (rc != 0) {
        /* the memory may be partially filled; forget it entirely */
        llama_memory_clear(mem, true);
        e->n_cache = 0;
        if (out) *out = res;
        return -1;
    }

    struct llama_sampler *smpl = make_sampler(e, sp);
    int32_t max_tokens = sp->max_tokens > 0 ? sp->max_tokens : 8192;
    char piece[256];
    res.stop_reason = AKN_STOP_MAX;

    for (int32_t i = 0; i < max_tokens; i++) {
        if (atomic_load(&e->cancel)) { res.stop_reason = AKN_STOP_CANCELLED; break; }
        llama_token tok = llama_sampler_sample(smpl, e->ctx, -1); /* also accepts the token */
        if (llama_vocab_is_eog(e->vocab, tok)) {
            /* keep the end-of-turn token in the cache so the next turn can reuse it */
            if (e->n_cache < e->n_ctx) {
                llama_token one = tok;
                int32_t at = e->n_cache;
                e->cache[at] = one;
                llama_batch_ext_clear(e->batch);
                int32_t idx = llama_batch_ext_add_token(e->batch, 0, one);
                llama_pos p = at;
                llama_batch_ext_set_pos(e->batch, idx, &p);
                if (llama_process(e->ctx, LLAMA_PROCESS_TYPE_DECODE, e->batch) == 0) {
                    e->n_cache = at + 1;
                }
            }
            res.stop_reason = AKN_STOP_EOG;
            break;
        }
        int32_t n = llama_token_to_piece(e->vocab, tok, piece, (int32_t) sizeof(piece), 0, true);
        res.n_generated++;
        if (n > 0 && cb != NULL && cb(piece, n, user) == 0) {
            res.stop_reason = AKN_STOP_CANCELLED;
        }
        if (e->n_cache + 1 >= e->n_ctx) {
            res.stop_reason = AKN_STOP_CTX_FULL;
            break;
        }
        /* feed the token back */
        int32_t at = e->n_cache;
        llama_batch_ext_clear(e->batch);
        int32_t idx = llama_batch_ext_add_token(e->batch, 0, tok);
        llama_pos p = at;
        llama_batch_ext_set_pos(e->batch, idx, &p);
        llama_batch_ext_set_output_logits(e->batch, idx, true);
        if (llama_process(e->ctx, LLAMA_PROCESS_TYPE_DECODE, e->batch) != 0) {
            res.stop_reason = AKN_STOP_ERROR;
            break;
        }
        e->cache[at] = tok;
        e->n_cache = at + 1;
        if (res.stop_reason == AKN_STOP_CANCELLED) break;
    }
    res.gen_ms = now_ms() - t1;
    llama_sampler_free(smpl);
    if (out) *out = res;
    return res.stop_reason == AKN_STOP_ERROR ? -1 : 0;
}
