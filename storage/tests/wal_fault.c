// Linux test executable only. No hooks are linked into the storage library.
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int __real_fdatasync(int fd);
int __real_fsync(int fd);

static int wal_fault(int fd) {
    const char *mode = getenv("LOLCOIN_WAL_CASE");
    if (!mode || access("armed", F_OK) != 0) return 0;

    // Only the temporary test DB's numbered WAL, never its MANIFEST or LOG.
    char link[64], path[PATH_MAX], dir[PATH_MAX];
    snprintf(link, sizeof(link), "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, path, sizeof(path) - 1);
    if (n <= 0 || !getcwd(dir, sizeof(dir))) return 0;
    path[n] = 0;
    size_t len = strlen(dir);
    if (strncmp(path, dir, len)) return 0;
    const int intent = !strcmp(mode, "intent");
    const char *prefix = intent ? "/state/journal/" : "/state/db/";
    if (strncmp(path + len, prefix, strlen(prefix))) return 0;
    const char *name = path + len + strlen(prefix);
    size_t digits = strspn(name, "0123456789");
    if (!digits || strcmp(name + digits, ".log")) return 0;

    if (intent) return 2;
    if (!strcmp(mode, "stop")) _exit(81);
    if (!strcmp(mode, "io")) {
        errno = EIO;
        return -1;
    }
    if (!strcmp(mode, "after")) return 1;
    return 0;
}

static int sync_wal(int fd, int (*real_sync)(int)) {
    int mode = wal_fault(fd);
    if (mode < 0) return -1;
    int result = real_sync(fd);
    if (mode == 2 && result == 0) _exit(84);
    if (mode == 1 && result == 0) _exit(82);
    return result;
}

int __wrap_fdatasync(int fd) { return sync_wal(fd, __real_fdatasync); }
int __wrap_fsync(int fd) { return sync_wal(fd, __real_fsync); }
