/* C API for objects loaded with the `load` directive. Source-compatible with GNU make's. */
#ifndef _GNUMAKE_H_
#define _GNUMAKE_H_
#define GMK_ABI_VERSION 1
#define GMK_EXPORT
typedef struct { const char *filenm; unsigned long lineno; } gmk_floc;
typedef char *(*gmk_func_ptr) (const char *nm, unsigned int argc, char **argv);
char *gmk_alloc (unsigned int sz);
void gmk_free (char *str);
char *gmk_expand (const char *str);
void gmk_eval (const char *buffer, const gmk_floc *floc);
void gmk_add_function (const char *name, gmk_func_ptr func, unsigned int min_args,
                       unsigned int max_args, unsigned int flags);
#define GMK_FUNC_DEFAULT  0x00
#define GMK_FUNC_NOEXPAND 0x01
#endif
