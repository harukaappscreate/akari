/*
 * Akari native layer — GPU telemetry through NVML.
 * Copyright (c) 2026 haruka_apps — MIT License
 *
 * libnvidia-ml.so.1 is installed together with the NVIDIA driver on first boot,
 * so it is loaded lazily with dlopen and nothing here depends on it at build time.
 * Only a handful of long-stable NVML entry points are used.
 */
#define _POSIX_C_SOURCE 200809L
#include "akari_native.h"

#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>

typedef void *nvmlDevice_t;
typedef int nvmlReturn_t; /* 0 = NVML_SUCCESS */

typedef struct { unsigned int gpu; unsigned int memory; } nvml_util_t;
typedef struct { unsigned long long total; unsigned long long free; unsigned long long used; } nvml_mem_t;

typedef nvmlReturn_t (*fn_init_t)(void);
typedef nvmlReturn_t (*fn_count_t)(unsigned int *);
typedef nvmlReturn_t (*fn_handle_t)(unsigned int, nvmlDevice_t *);
typedef nvmlReturn_t (*fn_name_t)(nvmlDevice_t, char *, unsigned int);
typedef nvmlReturn_t (*fn_temp_t)(nvmlDevice_t, int, unsigned int *);
typedef nvmlReturn_t (*fn_util_t)(nvmlDevice_t, nvml_util_t *);
typedef nvmlReturn_t (*fn_mem_t)(nvmlDevice_t, nvml_mem_t *);
typedef nvmlReturn_t (*fn_uint_t)(nvmlDevice_t, unsigned int *);
typedef nvmlReturn_t (*fn_clock_t)(nvmlDevice_t, int, unsigned int *);
typedef nvmlReturn_t (*fn_driver_t)(char *, unsigned int);

static struct {
    int         state; /* 0 = not tried, 1 = ready, -1 = unavailable */
    fn_count_t  count;
    fn_handle_t handle;
    fn_name_t   name;
    fn_temp_t   temp;
    fn_util_t   util;
    fn_mem_t    mem;
    fn_uint_t   power;
    fn_uint_t   power_limit;
    fn_uint_t   fan;
    fn_clock_t  clock;
    fn_driver_t driver;
} nv;

static pthread_mutex_t nv_lock = PTHREAD_MUTEX_INITIALIZER;

static int nv_open(void) {
    if (nv.state != 0) return nv.state;
    void *h = dlopen("libnvidia-ml.so.1", RTLD_NOW | RTLD_LOCAL);
    if (h == NULL) { nv.state = -1; return -1; }
    fn_init_t init = (fn_init_t) dlsym(h, "nvmlInit_v2");
    nv.count       = (fn_count_t)  dlsym(h, "nvmlDeviceGetCount_v2");
    nv.handle      = (fn_handle_t) dlsym(h, "nvmlDeviceGetHandleByIndex_v2");
    nv.name        = (fn_name_t)   dlsym(h, "nvmlDeviceGetName");
    nv.temp        = (fn_temp_t)   dlsym(h, "nvmlDeviceGetTemperature");
    nv.util        = (fn_util_t)   dlsym(h, "nvmlDeviceGetUtilizationRates");
    nv.mem         = (fn_mem_t)    dlsym(h, "nvmlDeviceGetMemoryInfo");
    nv.power       = (fn_uint_t)   dlsym(h, "nvmlDeviceGetPowerUsage");
    nv.power_limit = (fn_uint_t)   dlsym(h, "nvmlDeviceGetEnforcedPowerLimit");
    nv.fan         = (fn_uint_t)   dlsym(h, "nvmlDeviceGetFanSpeed");
    nv.clock       = (fn_clock_t)  dlsym(h, "nvmlDeviceGetClockInfo");
    nv.driver      = (fn_driver_t) dlsym(h, "nvmlSystemGetDriverVersion");
    if (init == NULL || nv.count == NULL || nv.handle == NULL || init() != 0) {
        nv.state = -1;
        return -1;
    }
    nv.state = 1;
    return 1;
}

int32_t akn_gpu_stats_json(char *buf, size_t len) {
    if (buf == NULL || len < 3) return -1;
    pthread_mutex_lock(&nv_lock);
    if (nv_open() != 1) {
        pthread_mutex_unlock(&nv_lock);
        return -1;
    }
    unsigned int count = 0;
    if (nv.count(&count) != 0) count = 0;

    char driver[96] = "";
    if (nv.driver) nv.driver(driver, sizeof(driver));

    size_t off = 0;
    off += (size_t) snprintf(buf + off, len - off, "[");
    for (unsigned int i = 0; i < count && off < len; i++) {
        nvmlDevice_t dev = NULL;
        if (nv.handle(i, &dev) != 0) continue;
        char name[96] = "GPU";
        unsigned int temp = 0, power = 0, plimit = 0, fan = 0, clk = 0;
        nvml_util_t util = { 0, 0 };
        nvml_mem_t mem = { 0, 0, 0 };
        if (nv.name)        nv.name(dev, name, sizeof(name));
        if (nv.temp)        nv.temp(dev, 0 /* NVML_TEMPERATURE_GPU */, &temp);
        if (nv.util)        nv.util(dev, &util);
        if (nv.mem)         nv.mem(dev, &mem);
        if (nv.power)       nv.power(dev, &power);
        if (nv.power_limit) nv.power_limit(dev, &plimit);
        if (nv.fan)         nv.fan(dev, &fan);
        if (nv.clock)       nv.clock(dev, 0 /* NVML_CLOCK_GRAPHICS */, &clk);
        for (char *c = name; *c; c++) if (*c == '"' || *c == '\\') *c = ' ';
        for (char *c = driver; *c; c++) if (*c == '"' || *c == '\\') *c = ' ';
        int n = snprintf(buf + off, len - off,
            "%s{\"index\":%u,\"name\":\"%s\",\"driver\":\"%s\",\"temp_c\":%u,\"util\":%u,"
            "\"mem_util\":%u,\"mem_used\":%llu,\"mem_total\":%llu,\"power_w\":%.1f,"
            "\"power_limit_w\":%.1f,\"fan\":%u,\"clock_mhz\":%u}",
            i == 0 ? "" : ",", i, name, driver, temp, util.gpu, util.memory,
            mem.used, mem.total, power / 1000.0, plimit / 1000.0, fan, clk);
        if (n < 0) break;
        off += (size_t) n;
    }
    if (off + 2 <= len) {
        buf[off++] = ']';
        buf[off] = '\0';
    }
    pthread_mutex_unlock(&nv_lock);
    return off < len ? (int32_t) off : -1;
}
