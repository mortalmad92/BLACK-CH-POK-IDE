/* First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
 * BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
 * PURPOSE: compare the review Rust FFI contract against installed native C headers.
 * BOUNDARY: CI-only compile/link witness; never linked into a product binary.
 * HANDOFF: docs/blackchpok_handoff.md
 */
#include <stddef.h>
#include <stdio.h>
#if defined(_WIN32)
#include <winsock2.h>
#else
#include <poll.h>
#endif

#if defined(BLACKCHPOK_EXPECT_X64)
#if !defined(_M_X64) && !defined(__x86_64__)
#error Expected native x86_64 compilation
#endif
#elif defined(BLACKCHPOK_EXPECT_ARM64)
#if !defined(_M_ARM64) && !defined(__aarch64__) && !defined(__arm64__)
#error Expected native ARM64 compilation
#endif
#else
#error Expected target architecture is required
#endif

_Static_assert(sizeof(void *) == 8, "64-bit target");
_Static_assert(sizeof(int) == 4 && sizeof(short) == 2, "C integer sizes");
#if defined(_WIN32)
_Static_assert(sizeof(SOCKET) == 8, "SOCKET size");
_Static_assert(sizeof(ULONG) == 4 && (ULONG)-1 > 0, "WSAPoll count");
_Static_assert(sizeof(WSAPOLLFD) == 16, "WSAPOLLFD size");
_Static_assert(_Alignof(WSAPOLLFD) == 8, "WSAPOLLFD alignment");
_Static_assert(offsetof(WSAPOLLFD, fd) == 0, "fd offset");
_Static_assert(offsetof(WSAPOLLFD, events) == 8, "events offset");
_Static_assert(offsetof(WSAPOLLFD, revents) == 10, "revents offset");
_Static_assert(POLLRDNORM == 0x0100 && POLLWRNORM == 0x0010, "normal readiness flags");
_Static_assert(POLLERR == 0x0001 && POLLHUP == 0x0002 && POLLNVAL == 0x0004, "terminal flags");
static INT (WSAAPI *volatile blackchpok_poll_signature)(LPWSAPOLLFD, ULONG, INT) = WSAPoll;
static int (WSAAPI *volatile blackchpok_error_signature)(void) = WSAGetLastError;
#else
#if defined(__linux__)
_Static_assert(sizeof(nfds_t) == 8, "Linux poll count size");
#elif defined(__APPLE__)
_Static_assert(sizeof(nfds_t) == 4, "Darwin poll count size");
#else
#error Unsupported native ABI target
#endif
_Static_assert((nfds_t)-1 > 0, "unsigned poll count");
_Static_assert(sizeof(struct pollfd) == 8, "pollfd size");
_Static_assert(_Alignof(struct pollfd) == 4, "pollfd alignment");
_Static_assert(offsetof(struct pollfd, fd) == 0, "fd offset");
_Static_assert(offsetof(struct pollfd, events) == 4, "events offset");
_Static_assert(offsetof(struct pollfd, revents) == 6, "revents offset");
_Static_assert(POLLIN == 0x0001 && POLLOUT == 0x0004, "normal readiness flags");
_Static_assert(POLLERR == 0x0008 && POLLHUP == 0x0010 && POLLNVAL == 0x0020, "terminal flags");
static int (*volatile blackchpok_poll_signature)(struct pollfd *, nfds_t, int) = poll;
#endif

int main(void) {
    if (blackchpok_poll_signature == NULL) return 1;
#if defined(_WIN32)
    if (blackchpok_error_signature == NULL) return 1;
#endif
    puts("BlackChpok native header ABI witness passed");
    return 0;
}
