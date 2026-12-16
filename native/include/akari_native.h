/*
 * Akari native layer (C11)
 * Copyright (c) 2026 haruka_apps — MIT License
 *
 * A small, stable C interface between the Rust system layer and llama.cpp.
 * The same header is compiled into two shared libraries:
 *   libakari_native_cuda.so  (llama.cpp with the CUDA backend, for NVIDIA GPUs)
 *   libakari_native_cpu.so   (CPU only, used as a fallback and for tests)
 * The Rust side loads one of them at runtime with dlopen.
 */
#ifndef AKARI_NATIVE_H
#define AKARI_NATIVE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define AKN_ABI_VERSION 1

typedef struct akn_engine akn_engine;

typedef struct {
    const char *model_path;
    int32_t n_ctx;        /* 0 = 32768 */
    int32_t n_batch;      /* 0 = 2048 */
    int32_t n_gpu_layers; /* -1 = all layers on the GPU */
    int32_t n_threads;    /* 0 = automatic */
    int32_t flash_attn;   /* -1 = auto, 0 = off, 1 = on */
} akn_load_params;

typedef struct {
    float    temperature;
    float    top_p;
    float    min_p;
    int32_t  top_k;
    float    presence_penalty;
    float    repeat_penalty;
    int32_t  max_tokens;
    uint32_t seed;
} akn_sample_params;

enum akn_stop_reason {
    AKN_STOP_EOG       = 0, /* the model finished its turn */
    AKN_STOP_MAX       = 1, /* max_tokens reached */
    AKN_STOP_CANCELLED = 2, /* akn_cancel() or the token callback asked to stop */
    AKN_STOP_CTX_FULL  = 3, /* the context window is full */
    AKN_STOP_ERROR     = -1
};

typedef struct {
    int32_t n_prompt;    /* tokens in the prompt */
    int32_t n_reused;    /* prompt tokens reused from the previous call (prefix cache) */
    int32_t n_generated; /* generated tokens */
    double  prompt_ms;   /* time spent on the prompt */
    double  gen_ms;      /* time spent generating */
    int32_t stop_reason; /* enum akn_stop_reason */
} akn_gen_result;

/* Return 0 to abort loading. progress is 0..1 */
typedef int (*akn_progress_cb)(float progress, void *user);
/* Called for every generated piece of text (raw bytes, may split UTF-8). Return 0 to stop. */
typedef int (*akn_token_cb)(const char *piece, int32_t len, void *user);

int32_t     akn_abi_version(void);
const char *akn_backend_name(void);  /* "cuda" or "cpu" */
const char *akn_llama_version(void);

/* Call once. log_level: 0 = errors only, 1 = warnings, 2 = info, 3 = debug */
void akn_init(int32_t log_level);

akn_engine *akn_load(const akn_load_params *params, akn_progress_cb cb, void *user,
                     char *err, size_t err_len);
void akn_free(akn_engine *engine);

/* Writes a JSON object describing the loaded model. Returns bytes written or -1. */
int32_t akn_info_json(akn_engine *engine, char *buf, size_t len);
/* The model's built-in chat template (Jinja). Returns length or -1 if none. */
int32_t akn_chat_template(akn_engine *engine, char *buf, size_t len);
/* Number of tokens the text would take (special tokens parsed). */
int32_t akn_count_tokens(akn_engine *engine, const char *text);

/* Runs one completion. Thread-compatible: call from one thread at a time. */
int32_t akn_generate(akn_engine *engine, const char *prompt, const akn_sample_params *sp,
                     akn_token_cb cb, void *user, akn_gen_result *out);
/* Thread-safe: asks a running akn_generate to stop at the next token. */
void akn_cancel(akn_engine *engine);
/* Forget the prefix cache (e.g. when a new conversation starts). */
void akn_reset(akn_engine *engine);

/* GPU telemetry through NVML (loaded with dlopen). JSON array, or -1 if NVML is unavailable. */
int32_t akn_gpu_stats_json(char *buf, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* AKARI_NATIVE_H */
