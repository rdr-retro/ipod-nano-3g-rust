#!/usr/bin/env python3
"""Translates the classes of an Android app (classes.dex) to C.

usage: dex2c.py classes.dex OUTDIR PREFIX [--native Class.method ...]

Only classes whose name starts with PREFIX (such as Lcom/example/game/) are translated.
Everything else that they use has to be written by hand: rt.h declares the types, and
OUTDIR/natives.txt lists the functions. --native replaces a method of the app too.

Each Dalvik register becomes up to five C variables, one per kind of value: i (int, and the
low half of a reference, for comparisons), f, o (reference), j (long) and d (double). The
type of a value is not always known when it is written: then it goes to all that fit.
"""
import argparse, os, re, struct
from collections import defaultdict

ap = argparse.ArgumentParser()
ap.add_argument("dex"); ap.add_argument("out"); ap.add_argument("prefix")
ap.add_argument("--native", nargs="*", default=[])
args = ap.parse_args()
D = open(args.dex, "rb").read()
u1 = lambda o: D[o]
u2 = lambda o: struct.unpack_from("<H", D, o)[0]
s2 = lambda o: struct.unpack_from("<h", D, o)[0]
u4 = lambda o: struct.unpack_from("<I", D, o)[0]
s4 = lambda o: struct.unpack_from("<i", D, o)[0]

def uleb(o):
    r = s = 0
    while True:
        b = D[o]; o += 1
        r |= (b & 127) << s; s += 7
        if b < 128:
            return r, o

def sleb(o):
    r = s = 0
    while True:
        b = D[o]; o += 1
        r |= (b & 127) << s; s += 7
        if b < 128:
            return (r - (1 << s) if b & 64 else r), o

ns, so, nt, to, np_, po, nf, fo, nm, mo, nc, co = struct.unpack_from("<12I", D, 56)

def mutf8(o):
    n, o = uleb(o)
    out = []
    for _ in range(n):
        a = D[o]
        if a < 0x80: out.append(a); o += 1
        elif a >> 5 == 6: out.append((a & 31) << 6 | D[o + 1] & 63); o += 2
        else: out.append((a & 15) << 12 | (D[o + 1] & 63) << 6 | D[o + 2] & 63); o += 3
    return out

STR = [mutf8(u4(so + 4 * i)) for i in range(ns)]
S = lambda i: "".join(map(chr, STR[i]))
TYPE = [S(u4(to + 4 * i)) for i in range(nt)]
def typelist(o):
    return [TYPE[u2(o + 4 + 2 * i)] for i in range(u4(o))] if o else []
PROTO = []
for i in range(np_):
    _, r, p = struct.unpack_from("<3I", D, po + 12 * i)
    PROTO.append((typelist(p), TYPE[r]))
FIELD = [(TYPE[u2(fo + 8 * i)], S(u4(fo + 8 * i + 4)), TYPE[u2(fo + 8 * i + 2)]) for i in range(nf)]
METHOD = [(TYPE[u2(mo + 8 * i)], S(u4(mo + 8 * i + 4)), PROTO[u2(mo + 8 * i + 2)]) for i in range(nm)]

class Method:
    pass
class Cls:
    pass
CLS = {}
for i in range(nc):
    ci, acc, sup, ifs, _, _, data, stat = struct.unpack_from("<8I", D, co + 32 * i)
    c = Cls()
    c.name, c.acc, c.ifaces = TYPE[ci], acc, typelist(ifs)
    c.sup = TYPE[sup] if sup != 0xFFFFFFFF else None
    c.sfields, c.ifields, c.methods, c.stat = [], [], [], stat
    if not c.name.startswith(args.prefix):
        continue
    CLS[c.name] = c
    if data:
        o = data; cnt = []
        for _ in range(4):
            v, o = uleb(o); cnt.append(v)
        for k, lst in ((0, c.sfields), (1, c.ifields)):
            idx = 0
            for _ in range(cnt[k]):
                d, o = uleb(o); a, o = uleb(o); idx += d; lst.append(FIELD[idx])
        for k in (2, 3):
            idx = 0
            for _ in range(cnt[k]):
                d, o = uleb(o); a, o = uleb(o); code, o = uleb(o); idx += d
                m = Method()
                m.cls, m.name, m.proto = c, METHOD[idx][1], METHOD[idx][2]
                m.acc, m.code, m.virtual, m.idx = a, code, k == 3, idx
                m.static = bool(a & 8)
                c.methods.append(m)

short = lambda t: t.strip("[")[1:-1].split("/")[-1].replace("$", "_") if t.strip("[").startswith("L") else t.strip("[")
mang = lambda t: re.sub(r"\W", "_", t.strip("L;"))
def sigm(p):
    def one(t):
        n = t.count("["); b = t.strip("[")
        return "A" * n + (short(b) if b[0] == "L" else b)
    return "_".join(one(t) for t in p[0]) or "V"
def ctype(t):
    return {"V": "void", "J": "int64_t", "F": "float", "D": "double"}.get(t, "int32_t" if t in "ZBSCI" else "Ref")
def stype(t):  # as stored in objects and arrays
    return {"Z": "int8_t", "B": "int8_t", "S": "int16_t", "C": "uint16_t"}.get(t, ctype(t))
kind = lambda t: {"J": "j", "F": "f", "D": "d"}.get(t, "i" if t in "ZBSCI" else "o")

for c in CLS.values():
    names = defaultdict(int)
    for m in c.methods: names[m.name] += 1
    for m in c.methods:
        n = m.name.replace("<init>", "new").replace("<clinit>", "clinit")
        m.cname = "M_%s_%s" % (short(c.name), n) + ("__" + sigm(m.proto) if names[m.name] > 1 else "")
        m.native = "%s.%s" % (short(c.name), n) in args.native or "%s.%s__%s" % (short(c.name), n, sigm(m.proto)) in args.native

def supers(t):
    while t in CLS:
        yield CLS[t]
        t = CLS[t].sup
def subclasses(t):
    return [c for c in CLS.values() if any(s.name == t for s in supers(c.name))]
def all_ifaces(t):
    out = set()
    for c in supers(t):
        todo = list(c.ifaces)
        while todo:
            i = todo.pop(); out.add(i)
            if i in CLS: todo += CLS[i].ifaces
    return out
def find_method(t, name, proto):
    for c in supers(t):
        for m in c.methods:
            if m.name == name and m.proto == proto:
                return m
    return None
def ext_super(t):
    while t in CLS: t = CLS[t].sup
    return t
def find_field(t, name, ftype, static):
    for c in supers(t):
        if (c.name, name, ftype) in (c.sfields if static else c.ifields): return c.name
    if static:
        for i in all_ifaces(t):
            if i in CLS and (i, name, ftype) in CLS[i].sfields: return i
    return ext_super(t)

natives, ext_statics, ext_types, used_classes = {}, {}, set(), set()
def native(t, name, proto, static):
    n = "N_%s_%s__%s" % (short(t), name.replace("<init>", "new"), sigm(proto))
    a = ([] if static else ["Ref"]) + [ctype(x) for x in proto[0]]
    natives[n] = "%s %s(%s);" % (ctype(proto[1]), n, ", ".join(a) or "void")
    return n

# Virtual tables
vslots = {}
def vtable(t):
    """List of (key, method) of a class."""
    c = CLS[t]
    if hasattr(c, "vt"): return c.vt
    vt = list(vtable(c.sup)) if c.sup in CLS else []
    for m in c.methods:
        if not m.virtual: continue
        key = (m.name, tuple(m.proto[0]), m.proto[1])
        for i, (k, _) in enumerate(vt):
            if k == key: vt[i] = (key, m); break
        else: vt.append((key, m))
    c.vt = vt
    return vt
def targets(t, name, proto):
    """Every method that a virtual or interface call can reach."""
    key = (name, tuple(proto[0]), proto[1]); out = {}
    for c in CLS.values():
        if c.acc & 0x600: continue  # abstract or interface: never an object
        if t not in [s.name for s in supers(c.name)] and t not in all_ifaces(c.name): continue
        for k, m in vtable(c.name):
            if k == key: out[m.cname] = m
    return list(out.values())

strings = {}
def string(i):
    strings[i] = 1
    return "((Ref)&STR_%d)" % i
def cls_ref(t):
    used_classes.add(t)
    return "(&K_%s)" % ("A" * t.count("[") + (mang(t.strip("[")) if t.strip("[")[0] == "L" else t.strip("[")))

has_clinit = {n for n, c in CLS.items() if any(m.name == "<clinit>" for m in c.methods)}
def init(t, inside):
    """Code to initialise a class before its first use."""
    t = next((c.name for c in supers(t) if c.name in has_clinit), None) if t in CLS else None
    if not t or any(s.name == t for s in supers(inside.name)): return ""
    return "INIT(%s); " % short(t)

FMT = {}
def fmt(ops, f):
    for o in ops: FMT[o] = f
fmt([0x00, 0x0e], "10x"); fmt([0x01, 0x04, 0x07, 0x21, *range(0x7b, 0x90), *range(0xb0, 0xd0)], "12x")
fmt([0x02, 0x05, 0x08], "22x"); fmt([0x03, 0x06, 0x09], "32x"); fmt([0x0a, 0x0b, 0x0c, 0x0d, 0x0f, 0x10, 0x11, 0x1d, 0x1e, 0x27], "11x")
fmt([0x12], "11n"); fmt([0x13, 0x16], "21s"); fmt([0x14, 0x17], "31i"); fmt([0x15, 0x19], "21h"); fmt([0x18], "51l")
fmt([0x1a, 0x1c, 0x1f, 0x22, *range(0x60, 0x6e)], "21c"); fmt([0x1b], "31c"); fmt([0x20, 0x23, *range(0x52, 0x60)], "22c")
fmt([0x24, *range(0x6e, 0x73)], "35c"); fmt([0x25, *range(0x74, 0x79)], "3rc"); fmt([0x26, 0x2b, 0x2c], "31t")
fmt([0x28], "10t"); fmt([0x29], "20t"); fmt([0x2a], "30t"); fmt([*range(0x2d, 0x32), *range(0x44, 0x52), *range(0x90, 0xb0)], "23x")
fmt(range(0x32, 0x38), "22t"); fmt(range(0x38, 0x3e), "21t"); fmt(range(0xd0, 0xd8), "22s"); fmt(range(0xd8, 0xe3), "22b")
SIZE = {"10x": 1, "12x": 1, "11n": 1, "11x": 1, "10t": 1, "20t": 2, "22x": 2, "21t": 2, "21s": 2, "21h": 2, "21c": 2, "23x": 2, "22b": 2,
        "22t": 2, "22s": 2, "22c": 2, "30t": 3, "32x": 3, "31i": 3, "31t": 3, "31c": 3, "35c": 3, "3rc": 3, "51l": 5}
sx = lambda v, n: v - (1 << n) if v >> (n - 1) else v

def translate(m):
    co_ = m.code
    nregs, nins, _, ntries = struct.unpack_from("<4H", D, co_)
    n = u4(co_ + 12); base = co_ + 16
    w = lambda pc: u2(base + 2 * pc)
    used, lines, labels = set(), {}, set()
    def R(r, k): used.add((r, k)); return "v%d%s" % (r, k)
    def setint(r, e): return "%s = %s;" % (R(r, "i"), e)
    def setbits(r, e): return "%s = %s; %s = I2F(%s);" % (R(r, "i"), e, R(r, "f"), R(r, "i"))
    def setref(r, e): return "%s = %s; %s = LOW(%s);" % (R(r, "o"), e, R(r, "i"), R(r, "o"))
    def setk(r, k, e):
        return {"i": setint, "o": setref}.get(k, lambda r, e: "%s = %s;" % (R(r, k), e))(r, e)
    def setwide(r, bits): return "%s = %s; %s = J2D(%s);" % (R(r, "j"), bits, R(r, "d"), R(r, "j"))

    # Handlers
    tries, thrower = [], None
    if ntries:
        t = base + 2 * n + (2 if n & 1 else 0); hb = t + 8 * ntries
        for k in range(ntries):
            st, cnt, off = u4(t + 8 * k), u2(t + 8 * k + 4), u2(t + 8 * k + 6)
            o = hb + off; sz, o = sleb(o); hs = []
            for _ in range(abs(sz)):
                ty, o = uleb(o); ad, o = uleb(o); hs.append((TYPE[ty], ad)); labels.add(ad)
            if sz <= 0: ad, o = uleb(o); hs.append((None, ad)); labels.add(ad)
            tries.append((st, st + cnt, hs))
    region_at = lambda pc: next((k + 1 for k, (a, b, _) in enumerate(tries) if a <= pc < b), 0)

    pc = 0; order = []; pending = None
    while pc < n:
        ins = w(pc); op = ins & 255; hi = ins >> 8
        if op == 0 and hi in (1, 2, 3):  # data
            if hi == 1: pc += 4 + 2 * w(pc + 1)
            elif hi == 2: pc += 2 + 4 * w(pc + 1)
            else: pc += 4 + (w(pc + 1) * (w(pc + 2) | w(pc + 3) << 16) + 1) // 2
            continue
        f = FMT[op]; A = hi & 15; B = hi >> 4; AA = hi; code = None
        BBBB = w(pc + 1) if SIZE[f] > 1 else 0
        b8, c8 = BBBB & 255, BBBB >> 8
        i32 = (BBBB | w(pc + 2) << 16) if SIZE[f] >= 3 else 0
        def go(d):
            labels.add(pc + d); return "goto L%d;" % (pc + d)
        bn, cn = b8, c8
        if op == 0x00: code = ";"
        elif op <= 0x09:
            d, s = {"12x": (A, B), "22x": (AA, BBBB), "32x": (BBBB, w(pc + 2) if f == "32x" else 0)}[f]
            k = (op - 1) // 3
            code = ("%s = %s; %s = %s;" % (R(d, "i"), R(s, "i"), R(d, "f"), R(s, "f")), "%s = %s; %s = %s;" % (R(d, "j"), R(s, "j"), R(d, "d"), R(s, "d")), setref(d, R(s, "o")))[k]
        elif op in (0x0a, 0x0b, 0x0c):
            k, e = pending; code = setk(AA, k, "res_" + k)
        elif op == 0x0d: code = setref(AA, "caught()")
        elif op == 0x0e: code = "RETURN();" if tries else "return;"
        elif op in (0x0f, 0x10, 0x11):
            v = R(AA, kind(m.proto[1])); code = "RETURN(%s);" % v if tries else "return %s;" % v
        elif op in (0x12, 0x13, 0x14, 0x15):
            v = {0x12: sx(B, 4), 0x13: sx(BBBB, 16), 0x14: sx(i32, 32), 0x15: sx(BBBB << 16, 32)}[op]; d = A if op == 0x12 else AA
            v = "INT32_MIN" if v == -2**31 else str(v)
            code = setbits(d, v) + (" %s = 0;" % R(d, "o") if v == "0" else "")
        elif op in (0x16, 0x17, 0x18, 0x19):
            v = {0x16: sx(BBBB, 16), 0x17: sx(i32, 32), 0x19: sx(BBBB << 48, 64)}.get(op)
            if op == 0x18: v = sx(BBBB | w(pc + 2) << 16 | w(pc + 3) << 32 | w(pc + 4) << 48, 64)
            code = setwide(AA, "(int64_t)0x%xULL" % (v & (1 << 64) - 1))
        elif op in (0x1a, 0x1b): code = setref(AA, string(BBBB if op == 0x1a else i32))
        elif op == 0x1c: code = setref(AA, "(Ref)%s" % cls_ref(TYPE[BBBB]))
        elif op in (0x1d, 0x1e): code = "NN(%s);" % R(AA, "o")
        elif op == 0x1f: code = "CAST(%s, %s);" % (R(AA, "o"), cls_ref(TYPE[BBBB]))
        elif op == 0x20: code = setint(A, "is(%s, %s)" % (R(B, "o"), cls_ref(TYPE[BBBB])))
        elif op == 0x21: code = setint(A, "LEN(%s)" % R(B, "o"))
        elif op == 0x22:
            t = TYPE[BBBB]; code = init(t, m.cls) + setref(AA, "new_object(%s)" % cls_ref(t))
        elif op == 0x23: code = setref(A, "new_array(%s, %s)" % (cls_ref(TYPE[BBBB]), R(B, "i")))
        elif op in (0x24, 0x25):
            regs = ([w(pc + 2) >> 4 * i & 15 for i in range(4)] + [A])[:B] if op == 0x24 else list(range(w(pc + 2), w(pc + 2) + AA))
            t = TYPE[BBBB]; e = t[1:]
            code = "res_o = new_array(%s, %d);" % (cls_ref(t), len(regs)) + "".join(" ((%s*)DATA(res_o))[%d] = %s;" % (stype(e), i, R(r, kind(e))) for i, r in enumerate(regs)); pending = ("o", 0); used.add((-1, "o"))
        elif op == 0x26:
            t = pc + sx(i32, 32); ew = w(t + 1); cnt = w(t + 2) | w(t + 3) << 16; raw = D[base + 2 * (t + 4):base + 2 * (t + 4) + ew * cnt]
            vals = struct.unpack("<%d%s" % (cnt, {1: "b", 2: "h", 4: "i", 8: "q"}[ew]), raw)
            lit = lambda v: "INT32_MIN" if v == -2**31 and ew == 4 else ("(int64_t)0x%xULL" % (v & 2**64 - 1) if ew == 8 else str(v))
            code = "{ static const int%d_t data[] = {%s}; memcpy(DATA(NN(%s)), data, sizeof data); }" % (8 * ew, ",".join(map(lit, vals)), R(AA, "o"))
        elif op == 0x27: code = "throw_(%s);" % R(AA, "o")
        elif op in (0x28, 0x29, 0x2a): code = go(sx(hi, 8) if op == 0x28 else sx(BBBB, 16) if op == 0x29 else sx(i32, 32))
        elif op in (0x2b, 0x2c):
            t = pc + sx(i32, 32); cnt = w(t + 1); first = (w(t + 2) | w(t + 3) << 16)
            if op == 0x2b: ks = [sx(first, 32) + i for i in range(cnt)]; ts = [sx(w(t + 4 + 2 * i) | w(t + 5 + 2 * i) << 16, 32) for i in range(cnt)]
            else: g = lambda i: sx(w(t + 2 + 2 * i) | w(t + 3 + 2 * i) << 16, 32); ks = [g(i) for i in range(cnt)]; ts = [g(cnt + i) for i in range(cnt)]
            code = "switch (%s) { %s }" % (R(AA, "i"), " ".join("case %s: %s" % ("INT32_MIN" if k == -2**31 else k, go(d)) for k, d in zip(ks, ts)))
        elif op in (0x2d, 0x2e, 0x2f, 0x30, 0x31):
            k = "ffddj"[op - 0x2d]; x, y = R(bn, k), R(cn, k)
            code = setint(AA, "%s > %s ? 1 : %s < %s ? -1 : %s == %s ? 0 : %d" % (x, y, x, y, x, y, {0x2d: -1, 0x2e: 1, 0x2f: -1, 0x30: 1, 0x31: 0}[op]))
        elif 0x32 <= op <= 0x3d:
            c_ = ["==", "!=", "<", ">=", ">", "<="][(op - 0x32) % 6]; two = op < 0x38
            code = "if (%s %s %s) %s" % (R(A if two else AA, "i"), c_, R(B, "i") if two else "0", go(sx(BBBB, 16)))
        elif 0x44 <= op <= 0x51:
            k = (op - 0x44) % 7; ty = ["int32_t", "int64_t", "Ref", "int8_t", "int8_t", "uint16_t", "int16_t"][k]; at = "AT(%s, %s, %s)" % (ty, R(bn, "o"), R(cn, "i"))
            if op < 0x4b: code = setbits(AA, at) if k == 0 else setwide(AA, at) if k == 1 else setref(AA, at) if k == 2 else setint(AA, at)
            else:
                # The kind of an int or float being stored is decided afterwards
                code = "%s = %s;" % (at, ("@I%d@" % AA) if k == 0 else ("@J%d@" % AA) if k == 1 else R(AA, "o") if k == 2 else R(AA, "i"))
        elif 0x52 <= op <= 0x6d:
            inst = op < 0x60; t, name, ft = FIELD[BBBB]; r = A if inst else AA; get = ((op - 0x52) if inst else (op - 0x60)) < 7
            owner = find_field(t, name, ft, not inst); pre = "" if inst else init(owner, m.cls)
            if inst:
                if owner not in CLS: ext_types.add(owner)
                loc = "((struct %s*)NN(%s))->%s" % (("C_" if owner in CLS else "X_") + short(owner), R(B, "o"), "f_" + name if owner in CLS else name)
            elif owner in CLS: loc = "S_%s_%s" % (short(owner), name)
            else: loc = "ES_%s_%s" % (short(owner), name); ext_statics[loc] = ctype(ft)
            code = pre + (setk(r, kind(ft), loc) if get else "%s = %s;" % (loc, R(r, kind(ft))))
        elif 0x6e <= op <= 0x78:
            t, name, proto = METHOD[BBBB]; k = (op - 0x6e) % 6
            regs = ([w(pc + 2) >> 4 * i & 15 for i in range(4)] + [A])[:B] if op < 0x74 else list(range(w(pc + 2), w(pc + 2) + AA))
            static = k == 3; ar = []
            if not static: this = R(regs.pop(0), "o"); ar.append(this)
            for x in proto[0]:
                ar.append(R(regs.pop(0), kind(x)))
                if x in "JD": regs.pop(0)
            pre = "" if static else "NN(%s); " % this
            if t.startswith("["): t = "Ljava/lang/Object;"
            tm = find_method(CLS[m.cls.name].sup if k == 1 else t, name, proto) if (t in CLS) else None
            if static: pre = init(tm.cls.name if tm else t, m.cls)
            ptr = "%s(*)(%s)" % (ctype(proto[1]), ", ".join(([] if static else ["Ref"]) + [ctype(x) for x in proto[0]]) or "void")
            if t not in CLS or (tm is None and k in (0, 1, 2, 3) and not targets(t, name, proto)):
                e = native(t if t not in CLS else ext_super(t), name, proto, static)
            elif k in (1, 2, 3): e = tm.cname
            else:
                tg = targets(t, name, proto)
                if len(tg) == 1: e = tg[0].cname
                elif not tg: e = "((%s)never)" % ptr
                elif k == 4: e = "((%s)interface_method(%s, %d))" % (ptr, this, BBBB); CLS[t].icalls = getattr(CLS[t], "icalls", {}); CLS[t].icalls[BBBB] = (name, proto)
                else:
                    key = (name, tuple(proto[0]), proto[1]); slot = [x for x, _ in vtable(t)].index(key)
                    e = "((%s)((Object*)%s)->cls->vtable[%d])" % (ptr, this, slot)
            call = "%s(%s)" % (e, ", ".join(ar)); rk = kind(proto[1])
            nx = u2(base + 2 * (pc + 3)) & 255 if pc + 3 < n else 0
            if proto[1] != "V" and nx in (0x0a, 0x0b, 0x0c): pending = (rk, 0); used.add((-1, rk)); code = "%sres_%s = %s;" % (pre, rk, call)
            else: code = "%s%s;" % (pre, call)
        elif 0x7b <= op <= 0x8f:
            tb = {0x7b: "ii-", 0x7c: "ii~", 0x7d: "jj-", 0x7e: "jj~", 0x7f: "ff-", 0x80: "dd-", 0x81: "ij(int64_t)", 0x82: "if(float)", 0x83: "id(double)", 0x84: "ji(int32_t)", 0x85: "jf(float)", 0x86: "jd(double)", 0x87: "fiF2I", 0x88: "fjF2J", 0x89: "fd(double)", 0x8a: "diD2I", 0x8b: "djD2J", 0x8c: "df(float)", 0x8d: "ii(int8_t)", 0x8e: "ii(uint16_t)", 0x8f: "ii(int16_t)"}[op]
            e = "%s(%s)" % (tb[2:], R(B, tb[0]))
            if tb[2:] == "-" and tb[0] == "i": e = "(int32_t)-(uint32_t)%s" % R(B, "i")
            if tb[2:] == "-" and tb[0] == "j": e = "(int64_t)-(uint64_t)%s" % R(B, "j")
            code = setk(A, tb[1], e)
        elif 0x90 <= op <= 0xcf or 0xd0 <= op <= 0xe2:
            if op < 0xb0: q = op - 0x90; d, x, y = AA, bn, cn
            elif op < 0xd0: q = op - 0xb0; d, x, y = A, A, B
            else: q = None
            if q is not None:
                k = "i" if q < 11 else "j" if q < 22 else "f" if q < 27 else "d"; o_ = (q if q < 11 else q - 11) if k in "ij" else (q - 22) % 5
                x = R(x, k); y = R(y, "i" if k == "j" and o_ >= 8 else k)
            else:
                k = "i"
                if op < 0xd8: d, x, y, o_ = A, R(B, "i"), sx(BBBB, 16), op - 0xd0
                else: d, x, y, o_ = AA, R(b8, "i"), sx(c8, 8), op - 0xd8
                if o_ == 1: x, y = y, x  # reverse subtraction
                y = "(%s)" % y; x = "(%s)" % x
            if k in "fd": e = ("%s + %s", "%s - %s", "%s * %s", "%s / %s", "FMOD(%s, %s)")[o_] % (x, y)
            else:
                T, U, bits = ("int32_t", "uint32_t", 31) if k == "i" else ("int64_t", "uint64_t", 63)
                e = (["(%s)((%s)%s %s (%s)%s)" % (T, U, x, "+-*"[o_], U, y)] if o_ < 3 else ["DIV%s(%s, %s)" % (k.upper(), x, y)] if o_ == 3 else ["REM%s(%s, %s)" % (k.upper(), x, y)] if o_ == 4 else
                     ["%s %s %s" % (x, "&|^"[o_ - 5], y)] if o_ < 8 else ["(%s)((%s)%s << (%s & %d))" % (T, U, x, y, bits)] if o_ == 8 else ["%s >> (%s & %d)" % (x, y, bits)] if o_ == 9 else ["(%s)((%s)%s >> (%s & %d))" % (T, U, x, y, bits)])[0]
            code = setk(d, k, e)
        assert code is not None, hex(op)
        lines[pc] = (code, op); order.append(pc)
        pc += SIZE[f]

    return nregs, nins, used, lines, order, labels, tries, region_at

def emit(m, out):
    ret = ctype(m.proto[1]); ps = []; loads = []
    params = ([] if m.static else ["L"]) + m.proto[0]
    head = "%s %s(%s)" % (ret, m.cname, ", ".join("%s p%d" % (ctype(t), i) for i, t in enumerate(params)) or "void")
    m.head = head
    if m.native or not m.code:
        return
    nregs, nins, used, lines, order, labels, tries, region_at = translate(m)
    r = nregs - nins
    for i, t in enumerate(params):
        k = kind(t); loads.append((r, k, i)); used.add((r, k));
        if k == "o": used.add((r, "i"))
        r += 2 if t in "JD" else 1
    out.append(head + " {")
    text = []
    known = None
    for p in order:
        c, op = lines[p]
        for r_ in re.findall(r"@I(\d+)@", c):
            r_ = int(r_); c = c.replace("@I%d@" % r_, choose(order, lines, p, r_, "i", "f", params, loads)); used.add((r_, "i"))
        for r_ in re.findall(r"@J(\d+)@", c):
            r_ = int(r_); c = c.replace("@J%d@" % r_, choose(order, lines, p, r_, "j", "d", params, loads)); used.add((r_, "j"))
        if p in labels: text.append("L%d:;" % p); known = None
        if tries:
            g = region_at(p)
            if g != known: text.append("    region = %d;" % g); known = g
        text.append("    " + c)
        if op in (0x28, 0x29, 0x2a, 0x0e, 0x0f, 0x10, 0x11, 0x27): known = None
    alltext = "\n".join(text)
    for a, b in set(re.findall(r"\bv(\d+)([ifojd])\b", alltext)): used.add((int(a), b))
    vol = "volatile " if tries else ""
    names = {"i": "int32_t", "f": "float", "j": "int64_t", "d": "double", "o": "Ref"}
    for k in "ifojd":
        vs = sorted(r for r, kk in used if kk == k and r >= 0)
        if vs:
            out.append("    %s%s %s;" % ("Ref " if k == "o" else names[k] + " ", vol, ", ".join("v%d%s = 0" % (r, k) for r in vs)))
        if (-1, k) in used: out.append("    %s %sres_%s = 0;" % (names[k], vol, k))
    if tries:
        out.append("    ENTER_TRY();")
        out.append("    if (__builtin_setjmp(ex.jump)) {\n        ex_top = &ex;\n        switch (region) {")
        for i, (_, _, hs) in enumerate(tries):
            out.append("        case %d:" % (i + 1))
            for ty, ad in hs:
                out.append("            %sgoto L%d;" % ("if (is(current_exception, %s)) " % cls_ref(ty) if ty else "", ad))
            out.append("            break;")
        out.append("        }\n        ex_top = ex.previous;\n        throw_(current_exception);\n    }")
    for r, k, i in loads:
        out.append("    v%d%s = p%d;%s" % (r, k, i, " v%di = LOW(p%d);" % (r, i) if k == "o" else ""))
    out += text
    if ret != "void": out.append("    __builtin_unreachable();")
    out.append("}\n")

def choose(order, lines, pc, r, a, b, params, loads):
    """a or b: which one was written last to a register, on some path to pc."""
    preds = defaultdict(list)
    for i, p in enumerate(order):
        c, op = lines[p]
        for t in re.findall(r"goto L(\d+);", c): preds[int(t)].append(p)
        if op not in (0x28, 0x29, 0x2a, 0x0e, 0x0f, 0x10, 0x11, 0x27) and i + 1 < len(order): preds[order[i + 1]].append(p)
    seen, todo, res = set(), [(p, r) for p in preds[pc]], set()
    while todo:
        p, reg = todo.pop()
        if (p, reg) in seen: continue
        seen.add((p, reg))
        c, op = lines[p]
        ks = {k for rr, k in re.findall(r"\bv(\d+)([ifojd]) = ", c) if int(rr) == reg}
        if ks and 1 <= op <= 9:  # a copy: go on with where it comes from
            reg = int(re.search(r" = v(\d+)", c)[1])
        elif ks:
            if not {a, b} <= ks: res |= ks & {a, b}
            continue
        if p == order[0]:
            res |= {k for rr, k, _ in loads if rr == reg} & {a, b}
        todo += [(q, reg) for q in preds[p]]
    if b in res and a not in res:
        return ("F2BITS(v%df)" if b == "f" else "D2BITS(v%dd)") % r
    if b in res and a in res: raise SystemExit("mixed kinds in a register: v%d at %d" % (r, pc))
    return "v%d%s" % (r, a)

# ---- Output ----
os.makedirs(args.out, exist_ok=True)
bodies = []
for c in CLS.values():
    out = []
    for m in c.methods: emit(m, out)
    bodies.append((c, out))

def static_values(c):
    vals = {}
    if not c.stat: return vals
    n, o = uleb(c.stat)
    for i in range(n):
        h = D[o]; o += 1; t = h & 31; a = h >> 5; raw = D[o:o + a + 1]
        if t in (0x1e, 0x1f): v = "0" if t == 0x1e else str(a)
        else:
            o += a + 1
            if t in (0x00, 0x02, 0x04, 0x06):
                x = int.from_bytes(raw, "little", signed=True); v = "INT32_MIN" if x == -2**31 and t == 4 else ("(int64_t)0x%xULL" % (x & 2**64 - 1) if t == 6 else str(x))
            elif t == 0x03: v = str(int.from_bytes(raw, "little"))
            elif t == 0x10: v = repr(struct.unpack("<f", b"\0" * (3 - a) + raw)[0]) + "f"
            elif t == 0x11: v = repr(struct.unpack("<d", b"\0" * (7 - a) + raw)[0])
            elif t == 0x17: v = string(int.from_bytes(raw, "little"))
            else: raise SystemExit("static value %#x" % t)
        vals[i] = v.replace("inf", "HUGE_VAL")
    return vals

h = ["/* Made by dex2c.py */", "#pragma once", '#include "rt.h"', ""]
def struct_def(c, done):
    if c.name in done: return
    if c.sup in CLS: struct_def(CLS[c.sup], done)
    done.add(c.name)
    h.append("struct C_%s {" % short(c.name))
    h.append("    struct %s base;" % ("C_" + short(c.sup) if c.sup in CLS else "X_" + short(c.sup)))
    if c.sup not in CLS: ext_types.add(c.sup)
    for _, n, t in c.ifields: h.append("    %s f_%s;" % (stype(t), n))
    h.append("};")
done = set()
for c in CLS.values(): struct_def(c, done)
for c in CLS.values():
    for _, n, t in c.sfields: h.append("extern %s S_%s_%s;" % (stype(t), short(c.name), n))
    for m in c.methods: h.append(m.head + ";")
h.append("")
for n in sorted(ext_statics): h.append("extern %s %s;" % (ext_statics[n], n))
for n in sorted(has_clinit): h.append("void init_%s(void); extern uint8_t inited_%s;" % (short(n), short(n)))

g = ['#include "game.h"', "/* Classes, constants and static variables */", ""]
roots = []
for c in CLS.values():
    vals = static_values(c)
    for i, (_, n, t) in enumerate(c.sfields):
        g.append("%s S_%s_%s = %s;" % (stype(t), short(c.name), n, vals.get(i, "0")))
        if kind(t) == "o": roots.append("S_%s_%s" % (short(c.name), n))
    if c.name in has_clinit:
        above = next((x.name for x in supers(c.sup) if x.name in has_clinit), None) if c.sup in CLS else None
        s = short(c.name); g.append("uint8_t inited_%s;\nvoid init_%s(void) { inited_%s = 1; %sM_%s_clinit(); }" % (s, s, s, "INIT(%s); " % short(above) if above else "", s))
# Class descriptors
allc = set(used_classes) | set(CLS)
for t in list(allc):
    while t.startswith("["): t = t[1:]; allc.add(t)
for c in CLS.values(): allc |= all_ifaces(c.name) | {ext_super(c.name), "Ljava/lang/String;"}
allc = {t for t in allc if t[0] == "[" or t[0] == "L" or t in "ZBSCIJFD"}
kname = lambda t: cls_ref(t)[2:-1]
for t in sorted(allc): h.append("extern const Class %s;" % kname(t))
ext_classes = []
for t in sorted(allc):
    k = kname(t)
    if t.startswith("["):
        e = t[1:]; g.append('const Class %s = {.name = "%s", .super = &K_java_lang_Object, .kind = %s, .item_size = sizeof(%s), .item = %s};' % (k, t, "K_REFS" if kind(e) == "o" else "K_DATA", stype(e), "&" + kname(e)))
    elif t in CLS:
        c = CLS[t]; s = short(t); refs = []
        # Only its own: the collector goes through the superclasses too
        refs = ["offsetof(struct C_%s, f_%s)" % (s, n) for _, n, ft in c.ifields if kind(ft) == "o"]
        g.append("static const uint16_t refs_%s[] = {%s};" % (s, ", ".join(refs + ["0"])))
        inter = bool(c.acc & 0x200)
        if not inter:
            g.append("static void *const vt_%s[] = {%s};" % (s, ", ".join("(void*)never" if not (m.code or m.native) else m.cname for _, m in vtable(t)) or "0"))
        ents = []
        if not c.acc & 0x600:
            for i in all_ifaces(t):
                for idx, (n, p) in getattr(CLS.get(i), "icalls", {}).items():
                    mm = find_method(t, n, p)
                    if mm: ents.append("{%d, %s}" % (idx, mm.cname))
        if ents: g.append("static const IMethod im_%s[] = {%s, {0, 0}};" % (s, ", ".join(sorted(ents))))
        g.append("static const Class *const if_%s[] = {%s};" % (s, ", ".join(["&" + kname(i) for i in sorted(all_ifaces(t))] + ["0"])))
        g.append('const Class %s = {.name = "%s", .super = %s, .kind = K_OBJECT, .size = sizeof(struct C_%s), .refs = refs_%s, .interfaces = if_%s%s%s};' % (k, t, "&" + kname(c.sup), s, s, s, "" if inter else ", .vtable = vt_" + s, ", .imethods = im_" + s if ents else ""))
    elif t[0] == "L": ext_classes.append(t)
    else: g.append('const Class %s = {.name = "%s", .kind = K_PRIMITIVE};' % (k, t))
for n in sorted({len(STR[i]) for i in strings}):
    h.append("struct Str%d { const Class *cls; int32_t length; uint16_t text[%d]; };" % (n, n + 1))
for i in sorted(strings):
    u = STR[i]; h.append("extern const struct Str%d STR_%d;" % (len(u), i))
    g.append("const struct Str%d STR_%d = {&K_java_lang_String, %d, {%s}}; /* %s */" % (len(u), i, len(u), ",".join(map(str, u + [0])), re.sub(r"[^ -)+-.0-~]", "?", S(i))))
for t in ext_classes:  # rt.c defines the ones that need more
    g.append('__attribute__((weak)) const Class %s = {.name = "%s", .super = %s, .kind = K_OBJECT, .size = sizeof(Object)};' % (kname(t), t, "0" if t == "Ljava/lang/Object;" else "&K_java_lang_Object"))
g.append("Ref *const static_roots[] = {%s, 0};" % ", ".join("&" + r for r in roots))
h.append("extern Ref *const static_roots[];")
h.append(""); h += [natives[n] for n in sorted(natives)]
open(args.out + "/game.h", "w").write("\n".join(h) + "\n")
open(args.out + "/data.c", "w").write("\n".join(g) + "\n")
parts = [[] for _ in range(8)]
for c, o in sorted(bodies, key=lambda x: -sum(map(len, x[1]))):
    min(parts, key=lambda p: sum(map(len, p))).extend(["/* ---- %s */" % c.name] + o)
for i, p in enumerate(parts): open("%s/code%d.c" % (args.out, i), "w").write('#include "game.h"\n\n' + "\n".join(p) + "\n")
with open(args.out + "/natives.txt", "w") as f:
    f.write("\n".join(natives[n] for n in sorted(natives)))
    f.write("\n\n# static variables\n" + "\n".join("%s %s;" % (ext_statics[n], n) for n in sorted(ext_statics)))
    f.write("\n\n# types with fields or subclasses\n" + "\n".join(sorted(ext_types)))
    f.write("\n\n# classes\n" + "\n".join(ext_classes) + "\n")
print("%d classes, %d methods, %d natives, %d strings" % (len(CLS), sum(len(c.methods) for c in CLS.values()), len(natives), len(strings)))
