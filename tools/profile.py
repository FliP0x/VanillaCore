"""Shows where a running Voxspire server spends its time, without changing it.

    python tools/profile.py PID [SECONDS] [workers]

Looks at the main thread, or at all others in turn, some hundred times a second. Needs the .pdb file next to the server. "self" is
time in the function's own code, "all" includes what it calls. Windows only.
"""
import collections, itertools, ctypes as C, ctypes.wintypes as W, pathlib, re, sys, time
K, D = C.WinDLL('kernel32', use_last_error=True), C.WinDLL('dbghelp', use_last_error=True)
Q, P = C.c_uint64, C.c_void_p

class THREADENTRY(C.Structure):
    _fields_ = [(n, W.DWORD) for n in ('size', 'usage', 'id', 'owner')] + [('base', W.LONG), ('delta', W.LONG), ('flags', W.DWORD)]

class ADDRESS(C.Structure):
    _fields_ = [('offset', Q), ('segment', W.WORD), ('mode', W.DWORD)]

class FRAME(C.Structure):
    _fields_ = [('pc', ADDRESS), ('ret', ADDRESS), ('frame', ADDRESS), ('stack', ADDRESS), ('bstore', ADDRESS), ('table', P), ('params', Q * 4), ('far', W.BOOL), ('virtual', W.BOOL), ('reserved', Q * 3), ('kd', C.c_byte * 256)]

class SYMBOL(C.Structure):
    _fields_ = [('size', W.ULONG), ('type', W.ULONG), ('r', Q * 2), ('index', W.ULONG), ('len', W.ULONG), ('base', Q), ('flags', W.ULONG), ('value', Q), ('address', Q), ('reg', W.ULONG), ('scope', W.ULONG), ('tag', W.ULONG), ('namelen', W.ULONG), ('maxlen', W.ULONG), ('name', C.c_char * 1024)]

for f, res, args in [(K.OpenProcess, P, [W.DWORD, W.BOOL, W.DWORD]), (K.OpenThread, P, [W.DWORD, W.BOOL, W.DWORD]), (K.CreateToolhelp32Snapshot, P, [W.DWORD, W.DWORD]), (K.Thread32First, W.BOOL, [P, P]), (K.Thread32Next, W.BOOL, [P, P]),
                     (K.CloseHandle, W.BOOL, [P]), (K.SuspendThread, W.DWORD, [P]), (K.ResumeThread, W.DWORD, [P]), (K.GetThreadContext, W.BOOL, [P, P]),
                     (D.SymInitialize, W.BOOL, [P, P, W.BOOL]), (D.SymSetOptions, W.DWORD, [W.DWORD]), (D.StackWalk64, W.BOOL, [W.DWORD, P, P, P, P, P, P, P, P]),
                     (D.SymFromAddr, W.BOOL, [P, Q, P, P]), (D.SymAddrIncludeInlineTrace, W.DWORD, [P, Q]), (D.SymQueryInlineTrace, W.BOOL, [P, Q, W.DWORD, Q, Q, P, P]), (D.SymFromInlineContext, W.BOOL, [P, Q, W.ULONG, P, P])]:
    f.restype, f.argtypes = res, args

def threads(pid):
    snap, e, out = K.CreateToolhelp32Snapshot(4, 0), THREADENTRY(), []
    e.size = C.sizeof(e)
    ok = K.Thread32First(snap, C.byref(e))
    while ok:
        if e.owner == pid:
            h = K.OpenThread(0x2 | 0x8 | 0x40, False, e.id)
            if h:
                out.append(h)
        ok = K.Thread32Next(snap, C.byref(e))
    K.CloseHandle(snap)
    return out

def main():
    pid, seconds = int(sys.argv[1]), float(sys.argv[2]) if len(sys.argv) > 2 else 10
    p = K.OpenProcess(0x1F0FFF, False, pid)
    path, n = C.create_unicode_buffer(1000), W.DWORD(1000)
    K.QueryFullProcessImageNameW(P(p), 0, path, C.byref(n))
    D.SymSetOptions(0x2 | 0x10)
    if not p or not D.SymInitialize(p, str(pathlib.Path(path.value).parent).encode(), True):
        raise SystemExit(f'cannot look into {pid}: {C.get_last_error()}')
    all_threads = threads(pid)
    workers = 'workers' in sys.argv  # The first thread runs the ticks.
    turn = itertools.cycle(all_threads[1:] if workers else all_threads[:1])
    raw = C.create_string_buffer(1232 + 16)
    ctx = C.addressof(raw) + 15 & ~15
    table, base = C.cast(D.SymFunctionTableAccess64, P), C.cast(D.SymGetModuleBase64, P)
    names, sym, off = {}, SYMBOL(), Q()

    def named(inline, pc):
        sym.size, sym.maxlen = 88, 1000
        ok = D.SymFromInlineContext(p, pc, inline, C.byref(off), C.byref(sym)) if inline is not None else D.SymFromAddr(p, pc, C.byref(off), C.byref(sym))
        return re.sub(r'::h[0-9a-f]{16}$|\$?\bimpl\$\d+::', '', sym.name.decode(errors='replace')) if ok else '?'

    def look(pc):
        """The functions at an address, innermost first, with those the compiler merged."""
        if pc not in names:
            n, c, i = D.SymAddrIncludeInlineTrace(p, pc), W.DWORD(), W.DWORD()
            out = []
            if n and D.SymQueryInlineTrace(p, pc, 0, pc, pc, C.byref(c), C.byref(i)):
                out = [named(c.value + k, pc) for k in range(n)]
            names[pc] = out + [named(None, pc)]
        return names[pc]

    own, whole, count, idle, end = collections.Counter(), collections.Counter(), 0, 0, time.time() + seconds
    pairs = collections.Counter()
    while time.time() < end:
        h = next(turn)
        C.memset(ctx, 0, 1232)
        C.cast(ctx + 48, C.POINTER(W.DWORD))[0] = 0x10000B
        K.SuspendThread(h)
        pcs = []
        if K.GetThreadContext(h, ctx):
            reg = lambda o: C.cast(ctx + o, C.POINTER(Q))[0]
            f = FRAME()
            f.pc.offset, f.stack.offset, f.frame.offset = reg(248), reg(152), reg(160)
            f.pc.mode = f.stack.mode = f.frame.mode = 3
            while len(pcs) < 60 and D.StackWalk64(0x8664, p, h, C.byref(f), ctx, None, table, base, None) and f.pc.offset:
                pcs.append(f.pc.offset)
        K.ResumeThread(h)
        stack = [n for i, a in enumerate(pcs) for n in look(a - (i > 0))]
        if any(n.startswith('vs_') and 'sched' not in n for n in stack) if workers else any('tick' in n for n in stack):
            count += 1
            own[stack[0]] += 1
            whole.update({n for n in stack if n.startswith('vs_') or 'eap' in n})
            ours = [n for n in stack if n.startswith('vs_')]
            pairs[' < '.join(ours[:3])] += 1
        else:
            idle += 1
        time.sleep(.001)
    print(f'{count} samples {"at work" if workers else "in a tick"}, {idle} elsewhere, {len(all_threads)} threads')
    for title, c, n in (('all', whole, 70), ('self', own, 25), ('where, from the inside out', pairs, 25)):
        print(f'-- {title}')
        for k, v in c.most_common(n):
            print(f'{v * 100 / max(count, 1):6.1f}%  {k[:170]}')

main()
