// Opens the app beside it with the variables in ../Resources/env, NAME=value,
// one a line: macOS gives an app LSEnvironment's, but never its HOME. It opens
// nothing when it cannot read them, so an app apart is never on another's home.
#include <limits.h>
#include <mach-o/dyld.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int count, char **words) {
    char here[PATH_MAX], at[PATH_MAX + 32], line[4096];
    uint32_t size = sizeof here;
    int set = 0;
    (void)count;
    if (_NSGetExecutablePath(here, &size) != 0) return 1;
    *strrchr(here, '/') = 0;
    snprintf(at, sizeof at, "%s/../Resources/env", here);
    FILE *env = fopen(at, "r");
    if (!env) return 1;
    while (fgets(line, sizeof line, env)) {
        line[strcspn(line, "\n")] = 0;
        char *value = strchr(line, '=');
        if (!value) continue;
        *value++ = 0;
        if (setenv(line, value, 1) != 0) return 1;
        set++;
    }
    fclose(env);
    if (!set) return 1;
    snprintf(at, sizeof at, "%s/weft-desktop", here);
    words[0] = at;
    execv(at, words);
    return 1;
}
