#!/usr/bin/env python3
"""Shows BATERIA.N3G, how the battery of the iPod went: battery.py FILE"""
import struct, sys, zlib

raw = open(sys.argv[1], "rb").read()
best = None
for copy in range(2):
    head = raw[copy * 6144:][:16]
    data = raw[copy * 6144 + 2048:][:4096]
    mark, number, size, crc = struct.unpack("<4sIII", head)
    if mark == b"N3GG" and size == 4096 and zlib.crc32(data) == crc and (best is None or number > best[0]):
        best = number, data
if best is None:
    sys.exit("nothing good in the file")
data = best[1]
count, = struct.unpack_from("<I", data)
print("minuto   mV  dormido  luz musica  paradas")
WHY = ["auriculares fuera", "boton", "no se puede leer", "sonido atascado", "el ordenador escribe", "fin de la lista", "lectura repetida"]
for i in range(max(0, count - 511), count):
    minutes, mv, asleep, flags, why = struct.unpack_from("<HHBBB", data, 8 * (1 + i % 511))
    if flags & 4:
        print("--- encendido")
    print("%6d %5d %7d%%  %s   %s      %s" % (minutes, mv, asleep, "si" if flags & 1 else "- ", "si" if flags & 2 else "- ", ", ".join(w for b, w in enumerate(WHY) if why >> b & 1)))
