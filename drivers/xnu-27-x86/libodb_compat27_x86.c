/*
 * OpenDarwinBoot — libodb_compat27_x86.c
 * Hybrid macOS 26.6.2 (x86_64) -> macOS 27.x (Golden Gate) DYLD_INTERPOSE shim.
 *
 * Allows x86_64 userspace binaries & macOS 26.6.2 frameworks to run natively on Intel/AMD
 * while presenting macOS 27.2.1 (26B131) product/build identifiers and bridging new APIs.
 */
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/sysctl.h>

#define DYLD_INTERPOSE(_replacement, _replacee) \
    __attribute__((used)) static struct { const void *replacement; const void *replacee; } \
    _interpose_##_replacee __attribute__((section("__DATA,__interpose"))) = { \
        (const void *)(unsigned long)&_replacement, \
        (const void *)(unsigned long)&_replacee \
    };

static const char *ODB_SPOOF_PRODUCT_VERSION = "27.2.1";
static const char *ODB_SPOOF_BUILD_VERSION   = "26B131";

static int odb_sysctlbyname(const char *name, void *oldp, size_t *oldlenp, void *newp, size_t newlen) {
    if (name && newp == NULL && oldlenp != NULL) {
        const char *val = NULL;
        if (strcmp(name, "kern.osproductversion") == 0) {
            val = ODB_SPOOF_PRODUCT_VERSION;
        } else if (strcmp(name, "kern.osversion") == 0) {
            val = ODB_SPOOF_BUILD_VERSION;
        }
        if (val != NULL) {
            size_t need = strlen(val) + 1;
            if (oldp == NULL) {
                *oldlenp = need;
                return 0;
            }
            if (*oldlenp >= need) {
                memcpy(oldp, val, need);
                *oldlenp = need;
                return 0;
            }
        }
    }
    return sysctlbyname(name, oldp, oldlenp, newp, newlen);
}

DYLD_INTERPOSE(odb_sysctlbyname, sysctlbyname)
