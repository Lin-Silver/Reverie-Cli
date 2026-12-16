#define _WIN32_WINNT 0x0A00
#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#include <windows.h>
#include <stdio.h>

int wmain(int argc, wchar_t **argv) {
    if (argc != 2) return 2;
    FILE *capture = _wfopen(argv[1], L"wb");
    if (!capture) return 3;
    setvbuf(capture, NULL, _IONBF, 0);
    HANDLE input = GetStdHandle(STD_INPUT_HANDLE), output = GetStdHandle(STD_OUTPUT_HANDLE);
    DWORD original = 0, mode = 0, written = 0;
    if (!GetConsoleMode(input, &original)) return 4;
    mode = (original & ~(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT)) | ENABLE_VIRTUAL_TERMINAL_INPUT;
    if (!SetConsoleMode(input, mode)) return 5;
    fprintf(capture, "{\"event\":\"ready\",\"mode\":%lu,\"pid\":%lu}\n", mode, GetCurrentProcessId());
    static const char ready[] = "\x1b[?2004hPROJECTION_INPUT_READY\r\n";
    WriteFile(output, ready, sizeof(ready) - 1, &written, NULL);
    int done = 0;
    while (!done) {
        WCHAR buffer[128];
        DWORD count = 0;
        if (!ReadConsoleW(input, buffer, 128, &count, NULL)) return 6;
        fprintf(capture, "{\"event\":\"read\",\"units\":[");
        unsigned emitted = 0;
        for (DWORD i = 0; i < count; i++) {
            if (buffer[i] == 0x1d) { done = 1; break; }
            fprintf(capture, "%s%u", emitted++ ? "," : "", (unsigned short)buffer[i]);
        }
        fprintf(capture, "]}\n");
    }
    fprintf(capture, "{\"event\":\"complete\"}\n");
    fclose(capture);
    SetConsoleMode(input, original);
    static const char finished[] = "\x1b[?2004lPROJECTION_INPUT_DONE\r\n";
    WriteFile(output, finished, sizeof(finished) - 1, &written, NULL);
    return 0;
}
