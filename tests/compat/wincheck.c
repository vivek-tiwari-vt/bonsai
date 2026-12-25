// Freestanding ARM64 Windows utility. Only the Win32 API is imported.
typedef unsigned long DWORD;
typedef void *HANDLE;
__declspec(dllimport) HANDLE CreateFileW(const unsigned short *, DWORD, DWORD,
                                         void *, DWORD, DWORD, HANDLE);
__declspec(dllimport) int WriteFile(HANDLE, const void *, DWORD, DWORD *, void *);
__declspec(dllimport) int CloseHandle(HANDLE);
__declspec(dllimport) __declspec(noreturn) void ExitProcess(unsigned int);

void start(void) {
    // GENERIC_WRITE, CREATE_NEW. Never overwrite a pre-existing result.
    HANDLE file = CreateFileW(L"wincheck.txt", 0x40000000, 0, 0, 1, 0x80, 0);
    if (file == (HANDLE)-1) ExitProcess(2);
    static const char receipt[] = "Written by Windows ARM64";
    DWORD written = 0;
    int ok = WriteFile(file, receipt, sizeof(receipt) - 1, &written, 0);
    if (!CloseHandle(file) || !ok || written != sizeof(receipt) - 1) ExitProcess(3);
    ExitProcess(0);
}
