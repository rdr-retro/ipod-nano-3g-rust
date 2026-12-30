#!/usr/bin/env python3
"""Functions of Android that are not here, for what the game never calls.
usage: stubs.py gen/natives.txt undefined-names.txt > stubs.c"""
import re, sys
wanted = set(open(sys.argv[2]).read().split())
print('#include "game.h"\n#include "plat.h"')
for line in open(sys.argv[1]):
    m = re.match(r'(\S.*?) ?(N_\w+)\((.*)\);', line)
    if m and m[2] in wanted:
        kinds = [] if m[3] == 'void' else m[3].split(', ')
        args = ', '.join(f'{k} p{i}' for i, k in enumerate(kinds)) or 'void'
        print(f'{m[1]} {m[2]}({args}) {{ plat_log("not here", __func__, 0);{"" if m[1] == "void" else " return 0;"} }}')
