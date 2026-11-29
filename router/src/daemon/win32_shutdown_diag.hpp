#pragma once
// Debug-only diagnostics (build with -DSROUTER_SHUTDOWN_DIAG): logs the stack of every C++ throw
// (first chance, before unwinding) and, if std::terminate is reached, the stacks of all threads,
// to shutdown-diag.log next to the exe.  Addresses are raw; symbolize offline with addr2line.
#ifndef PSAPI_VERSION
#define PSAPI_VERSION 2
#endif
#include <windows.h>
#include <psapi.h>
#include <tlhelp32.h>

#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <exception>

namespace srouter_diag
{
    inline FILE* f = nullptr;
    inline CRITICAL_SECTION cs;
    inline std::atomic<int> nthrows{0};

    inline void stamp(const char* what, DWORD tid)
    {
        SYSTEMTIME st;
        GetLocalTime(&st);
        wchar_t* name = nullptr;
        using GTD = HRESULT(WINAPI*)(HANDLE, PWSTR*);
        static auto gtd = reinterpret_cast<GTD>(GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "GetThreadDescription"));
        HANDLE h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, FALSE, tid);
        if (h && gtd)
            gtd(h, &name);
        if (h)
            CloseHandle(h);
        fprintf(f, "== %02d:%02d:%02d.%03d %s tid=%lu name=%ls\n", st.wHour, st.wMinute, st.wSecond, st.wMilliseconds, what,
                tid, name ? name : L"?");
        if (name)
            LocalFree(name);
    }

    inline void walk(CONTEXT ctx)
    {
        for (int i = 0; i < 80 && ctx.Rip; i++)
        {
            fprintf(f, "  #%02d %016llx\n", i, (unsigned long long)ctx.Rip);
            DWORD64 base = 0;
            auto* fe = RtlLookupFunctionEntry(ctx.Rip, &base, nullptr);
            if (!fe)
            {
                if (ctx.Rsp == 0)
                    break;
                ctx.Rip = *reinterpret_cast<DWORD64*>(ctx.Rsp);
                ctx.Rsp += 8;
            }
            else
            {
                PVOID hd;
                DWORD64 ef;
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, ctx.Rip, fe, &ctx, &hd, &ef, nullptr);
            }
        }
        fflush(f);
    }

    inline void modules()
    {
        HMODULE mods[512];
        DWORD need = 0;
        if (!EnumProcessModules(GetCurrentProcess(), mods, sizeof(mods), &need))
            return;
        for (DWORD i = 0; i < need / sizeof(HMODULE) && i < 512; i++)
        {
            MODULEINFO mi{};
            char name[MAX_PATH] = "";
            GetModuleInformation(GetCurrentProcess(), mods[i], &mi, sizeof(mi));
            GetModuleBaseNameA(GetCurrentProcess(), mods[i], name, sizeof(name));
            fprintf(f, "  module %016llx +%08lx %s\n", (unsigned long long)mi.lpBaseOfDll, mi.SizeOfImage, name);
        }
    }

    inline LONG CALLBACK veh(EXCEPTION_POINTERS* ep)
    {
        if (ep->ExceptionRecord->ExceptionCode == 0x20474343 && nthrows.fetch_add(1) < 300)  // GCC C++ throw
        {
            EnterCriticalSection(&cs);
            stamp("C++ throw", GetCurrentThreadId());
            walk(*ep->ContextRecord);
            LeaveCriticalSection(&cs);
        }
        return EXCEPTION_CONTINUE_SEARCH;
    }

    inline void on_terminate()
    {
        EnterCriticalSection(&cs);
        DWORD me = GetCurrentThreadId();
        stamp("std::terminate (this thread)", me);
        fprintf(f, "  current exception present: %s\n", std::current_exception() ? "yes" : "no");
        CONTEXT c{};
        RtlCaptureContext(&c);
        walk(c);
        modules();
        HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        THREADENTRY32 te{sizeof(te)};
        for (BOOL ok = Thread32First(snap, &te); ok; ok = Thread32Next(snap, &te))
        {
            if (te.th32OwnerProcessID != GetCurrentProcessId() || te.th32ThreadID == me)
                continue;
            stamp("other thread", te.th32ThreadID);
            HANDLE h = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT, FALSE, te.th32ThreadID);
            if (!h)
                continue;
            if (SuspendThread(h) != (DWORD)-1)
            {
                CONTEXT tc{};
                tc.ContextFlags = CONTEXT_FULL;
                if (GetThreadContext(h, &tc))
                    walk(tc);
            }
            CloseHandle(h);  // left suspended: we abort next
        }
        fprintf(f, "== abort\n");
        fflush(f);
        std::abort();
    }

    inline void install()
    {
        wchar_t p[MAX_PATH];
        DWORD n = GetModuleFileNameW(nullptr, p, MAX_PATH);
        while (n && p[n - 1] != L'\\')
            n--;
        wcscpy(p + n, L"shutdown-diag.log");
        f = _wfopen(p, L"a");
        if (!f)
            return;
        InitializeCriticalSection(&cs);
        stamp("start", GetCurrentThreadId());
        fprintf(f, "  exe base %016llx\n", (unsigned long long)GetModuleHandleW(nullptr));
        fflush(f);
        AddVectoredExceptionHandler(1, veh);
        std::set_terminate(on_terminate);
    }

    inline struct Init
    {
        Init() { install(); }
    } init;
}  // namespace srouter_diag
