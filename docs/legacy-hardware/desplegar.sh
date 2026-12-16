#!/bin/bash
# Despliega en las tres máquinas confirmatorias lo que corre el estudio:
# el MISMO braze-bench estático y el MISMO braze (del commit actual), las
# especificaciones, las suites y lanzar-noche.sh. Se ejecuta desde la
# máquina de referencia, en la raíz del repo, con acceso SSH a t430 y
# sentinel. No lanza nada.
#
#   docs/legacy-hardware/desplegar.sh [--sin-compilar]
#
# Deja en cada máquina ~/legacy-hw/{braze-bench,lanzar-noche.sh,harnesses/,suites/}
# y ~/bin/braze (el anterior queda como ~/bin/braze.bak-<fecha>).
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
REMOTAS="t430 sentinel"
BENCH=target/x86_64-unknown-linux-musl/release/braze-bench
BRAZE=target/release/braze
TOOLCHAIN=1.100.0

if [ "${1:-}" != "--sin-compilar" ]; then
    if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
        echo "hay cambios sin commit: el binario quedaría marcado -dirty. Hacer commit primero." >&2
        exit 1
    fi
    # ring necesita un compilador de C para musl; gcc sirve con rust-lld.
    CC_x86_64_unknown_linux_musl=gcc CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
        ~/bin/correr --cpu 4 --nombre legacy-hw-build -- \
        cargo build --release --target x86_64-unknown-linux-musl -p braze-bench
    ~/bin/correr --cpu 4 --nombre legacy-hw-build -- cargo build --release -p braze-cli
fi

echo "commit: $(git rev-parse --short HEAD)"
sha_bench=$(sha256sum "$BENCH" | cut -d' ' -f1)
sha_braze=$(sha256sum "$BRAZE" | cut -d' ' -f1)
echo "braze-bench $sha_bench"
echo "braze       $sha_braze"

preparar='mkdir -p ~/legacy-hw/harnesses/referencia ~/legacy-hw/suites ~/legacy-hw/resultados ~/bin'
instalar_braze='if [ -e ~/bin/braze ] && ! cmp -s ~/bin/braze ~/legacy-hw/braze.nuevo; then cp -p ~/bin/braze ~/bin/braze.bak-$(date +%F); fi; mv ~/legacy-hw/braze.nuevo ~/bin/braze; chmod 755 ~/bin/braze ~/legacy-hw/braze-bench ~/legacy-hw/lanzar-noche.sh'
verificar="sha256sum ~/legacy-hw/braze-bench ~/bin/braze | cut -d' ' -f1 | tr '\n' ' '"
toolchain="PATH=\$HOME/.cargo/bin:\$PATH; rustup toolchain list | grep -q '^$TOOLCHAIN' || rustup toolchain install $TOOLCHAIN --profile minimal >/dev/null 2>&1; RUSTUP_TOOLCHAIN=$TOOLCHAIN rustc --version"

archivos_harness=(docs/legacy-hardware/harnesses/*.toml)
archivos_ref=(docs/legacy-hardware/harnesses/referencia/*.toml)
suites=(crates/braze-bench/suites/discriminating.toml crates/braze-bench/suites/legacy-tools.toml)

# Máquina de referencia (local).
bash -c "$preparar"
cp "$BENCH" ~/legacy-hw/braze-bench
cp "$BRAZE" ~/legacy-hw/braze.nuevo
cp docs/legacy-hardware/lanzar-noche.sh ~/legacy-hw/
cp "${archivos_harness[@]}" ~/legacy-hw/harnesses/
cp "${archivos_ref[@]}" ~/legacy-hw/harnesses/referencia/
cp "${suites[@]}" ~/legacy-hw/suites/
bash -c "$instalar_braze"
echo "referencia: $(bash -c "$verificar") $(bash -c "$toolchain")"

for m in $REMOTAS; do
    ssh -o BatchMode=yes "$m" "$preparar"
    scp -q -o BatchMode=yes "$BENCH" "$m:legacy-hw/braze-bench"
    scp -q -o BatchMode=yes "$BRAZE" "$m:legacy-hw/braze.nuevo"
    scp -q -o BatchMode=yes docs/legacy-hardware/lanzar-noche.sh "$m:legacy-hw/"
    scp -q -o BatchMode=yes "${archivos_harness[@]}" "$m:legacy-hw/harnesses/"
    scp -q -o BatchMode=yes "${archivos_ref[@]}" "$m:legacy-hw/harnesses/referencia/"
    scp -q -o BatchMode=yes "${suites[@]}" "$m:legacy-hw/suites/"
    ssh -o BatchMode=yes "$m" "$instalar_braze"
    echo "$m: $(ssh -o BatchMode=yes "$m" "$verificar") $(ssh -o BatchMode=yes "$m" "$toolchain")"
done
echo "esperado: $sha_bench $sha_braze"
