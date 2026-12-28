/* 每个文件前面都先读这个：这几个解码器会往控制台写字，一律不写。 */
#include <stdio.h>
#undef printf
#define printf(...) ((void)0)
#undef fprintf
#define fprintf(...) ((void)0)
/* uavs3d 的 win32thread.c 用了 calloc 却没写。 */
#include <stdlib.h>
