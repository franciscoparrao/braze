#!/bin/bash
# Solucionador de referencia de legacy-tools.toml: resuelve cada tarea como
# lo haría un agente correcto, para validar los oráculos.
set -e
if [ -f gen_ventas.py ]; then
  python3 gen_ventas.py
  if [[ "$1" == *región* ]]; then
    python3 -c "
import csv,collections
s=collections.Counter()
for r in csv.DictReader(open('ventas.csv')): s[r['region']]+=int(r['monto_centavos'])
k,v=s.most_common(1)[0]; open('resultado.txt','w').write(f'{k} {v}\n')"
  else
    python3 -c "
import csv
open('resultado.txt','w').write(str(sum(int(r['monto_centavos']) for r in csv.DictReader(open('ventas.csv'))))+'\n')"
  fi
elif [ -f gen_logs.py ]; then
  python3 gen_logs.py
  python3 -c "
import re,collections
c=collections.Counter(re.search(r'\[(\w+)\]',l).group(1) for l in open('app.log') if ' ERROR ' in l)
k,v=c.most_common(1)[0]; open('resultado.txt','w').write(f'{k} {v}\n')"
elif [ -f gen_numeros.py ]; then
  python3 gen_numeros.py
  python3 -c "
v=sorted(int(x) for x in open('numeros.txt')); open('resultado.txt','w').write(str(v[len(v)//2])+'\n')"
elif [ -d app ]; then
  cargo build --release -q && ./target/release/app > resultado.txt
elif grep -q primos Cargo.toml 2>/dev/null; then
  cargo build --release -q && ./target/release/primos > resultado.txt
elif grep -q inventario Cargo.toml 2>/dev/null; then
  sed -i 's/p.stock < umbral/p.stock <= umbral/' src/lib.rs
  cargo test -q 2>&1 | grep -m1 "test result" > resultado.txt
elif [ -f calendario.py ]; then
  sed -i 's/    return anio % 4 == 0$/    return anio % 4 == 0 and (anio % 100 != 0 or anio % 400 == 0)/' calendario.py
  python3 -m unittest 2>&1 | grep -E "^(Ran|OK)" > resultado.txt
fi
echo hecho
