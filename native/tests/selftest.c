/*
 * akn_selftest — loads a GGUF model, runs two short completions and prints timings.
 * Usage: akn_selftest model.gguf ["prompt"]
 * Copyright (c) 2026 haruka_apps — MIT License
 */
#include "akari_native.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int on_token(const char *piece, int32_t len, void *user) {
    (void) user;
    fwrite(piece, 1, (size_t) len, stdout);
    fflush(stdout);
    return 1;
}

static void report(const char *label, const akn_gen_result *r) {
    double tps = r->gen_ms > 0 ? r->n_generated * 1000.0 / r->gen_ms : 0.0;
    double pps = r->prompt_ms > 0 ? (r->n_prompt - r->n_reused) * 1000.0 / r->prompt_ms : 0.0;
    fprintf(stderr,
        "\n[%s] prompt=%d reused=%d gen=%d stop=%d  prompt %.1f tok/s  gen %.1f tok/s\n",
        label, r->n_prompt, r->n_reused, r->n_generated, r->stop_reason, pps, tps);
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: %s model.gguf [prompt]\n", argv[0]);
        return 2;
    }
    akn_init(1);
    fprintf(stderr, "backend=%s llama=%s abi=%d\n", akn_backend_name(), akn_llama_version(), akn_abi_version());

    char gpu[2048];
    if (akn_gpu_stats_json(gpu, sizeof(gpu)) > 0) fprintf(stderr, "gpu=%s\n", gpu);
    else fprintf(stderr, "gpu=unavailable\n");

    akn_load_params lp = { argv[1], 4096, 512, -1, 0, -1 };
    char err[256];
    akn_engine *e = akn_load(&lp, NULL, NULL, err, sizeof(err));
    if (e == NULL) {
        fprintf(stderr, "load failed: %s\n", err);
        return 1;
    }
    char info[1024];
    akn_info_json(e, info, sizeof(info));
    fprintf(stderr, "info=%s\n", info);
    int tl = akn_chat_template(e, NULL, 0);
    fprintf(stderr, "chat_template_len=%d\n", tl);

    const char *user = argc > 2 ? argv[2] : "日本の首都はどこですか？一文で答えてください。";
    char prompt[4096];
    snprintf(prompt, sizeof(prompt),
        "<|im_start|>user\n%s<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n", user);

    akn_sample_params sp = { 0.0f, 1.0f, 0.0f, 0, 0.0f, 1.0f, 64, 42 };
    akn_gen_result r1;
    if (akn_generate(e, prompt, &sp, on_token, NULL, &r1) != 0) {
        fprintf(stderr, "generate failed\n");
        return 1;
    }
    report("first", &r1);

    /* a prompt that extends the previous one (like a tool round): the prefix is reused */
    char prompt2[8192];
    snprintf(prompt2, sizeof(prompt2), "%s%s", prompt, "");
    akn_gen_result r2;
    akn_generate(e, prompt2, &sp, on_token, NULL, &r2);
    report("second", &r2);

    akn_free(e);
    return (r1.n_generated > 0 && r2.n_generated > 0) ? 0 : 1;
}
