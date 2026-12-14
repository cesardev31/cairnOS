#include <stdio.h>
#include <gnu/libc-version.h>
int main(void) {
    printf("CairnOS libc=%s\n", gnu_get_libc_version());
    return 0;
}
