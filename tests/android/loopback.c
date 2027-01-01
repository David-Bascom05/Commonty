// The emulator reaches its phone's modem at ::1, and asks only for addresses
// of the kinds this machine has, where the C library does not count ::1 itself.
// A build's sandbox has no other IPv6 address, so the phone was without a
// carrier's network. Loaded before the emulator: it asks without that condition
#define _GNU_SOURCE
#include <dlfcn.h>
#include <netdb.h>

int getaddrinfo(const char *node, const char *service, const struct addrinfo *hints, struct addrinfo **out) {
  static int (*next)(const char *, const char *, const struct addrinfo *, struct addrinfo **);
  if (!next) next = (int (*)(const char *, const char *, const struct addrinfo *, struct addrinfo **))dlsym(RTLD_NEXT, "getaddrinfo");
  if (!hints) return next(node, service, hints, out);
  struct addrinfo h = *hints;
  h.ai_flags &= ~AI_ADDRCONFIG;
  return next(node, service, &h, out);
}
