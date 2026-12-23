// getrandom from a seed (RANDOM_SEED), so a walk repeats: LD_PRELOAD
#define _GNU_SOURCE
#include <stdarg.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/syscall.h>
#include <sys/types.h>
static uint64_t s; static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER;
static ssize_t fill(unsigned char *b, size_t n) {
  pthread_mutex_lock(&m);
  if (!s) { const char *e = getenv("RANDOM_SEED"); s = (e ? strtoull(e, 0, 10) : 1) * 0x9e3779b97f4a7c15ull | 1; }
  for (size_t i = 0; i < n; i++) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; b[i] = s >> 32; }
  pthread_mutex_unlock(&m);
  return n;
}
ssize_t getrandom(void *b, size_t n, unsigned f) { return fill(b, n); }
long syscall(long k, ...) {
  va_list a; va_start(a, k); long v[6]; for (int i = 0; i < 6; i++) v[i] = va_arg(a, long); va_end(a);
  if (k == SYS_getrandom) return fill((void *)v[0], v[1]);
  static long (*real)(long, ...); if (!real) real = dlsym(RTLD_NEXT, "syscall");
  return real(k, v[0], v[1], v[2], v[3], v[4], v[5]);
}
// the stream begun anew: both versions' steps draw the same (main.rs, fixed)
void fixed_random(uint64_t seed) { pthread_mutex_lock(&m); s = seed * 0x9e3779b97f4a7c15ull | 1; pthread_mutex_unlock(&m); }
