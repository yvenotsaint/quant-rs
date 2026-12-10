#!/usr/bin/env bash
# install-quantlib-1.38.sh: Pre-bake QuantLib C++ v1.38 static library into /opt/quantlib-1.38
# for the self-hosted Linux CI runner (Stage 4 Parity Oracle).
#
# Usage:
#   sudo ./scripts/install-quantlib-1.38.sh
#   PREFIX=/opt/quantlib-1.38 JOBS=8 ./scripts/install-quantlib-1.38.sh

set -euo pipefail

QL_VERSION="1.38"
PREFIX="${PREFIX:-/opt/quantlib-1.38}"
JOBS="${JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)}"
WORKDIR="$(mktemp -d)"
trap 'rm -rf "$WORKDIR"' EXIT

echo "==> Installing QuantLib v${QL_VERSION} (static, C++17) into ${PREFIX} (jobs=${JOBS})"

TARBALL="QuantLib-${QL_VERSION}.tar.gz"
URL="https://github.com/lballabio/QuantLib/releases/download/v${QL_VERSION}/${TARBALL}"

curl -fSL -o "${WORKDIR}/${TARBALL}" "${URL}"
tar -xzf "${WORKDIR}/${TARBALL}" -C "${WORKDIR}"

cmake -S "${WORKDIR}/QuantLib-${QL_VERSION}" \
      -B "${WORKDIR}/build" \
      -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_CXX_STANDARD=17 \
      -DCMAKE_INSTALL_PREFIX="${PREFIX}" \
      -DBUILD_SHARED_LIBS=OFF \
      -DQL_BUILD_EXAMPLES=OFF \
      -DQL_BUILD_TEST_SUITE=OFF \
      -DQL_BUILD_BENCHMARK=OFF \
      -DQL_USE_STD_SHARED_PTR=ON \
      -DQL_USE_STD_ANY=ON \
      -DQL_USE_STD_OPTIONAL=ON

cmake --build "${WORKDIR}/build" -j "${JOBS}"
cmake --install "${WORKDIR}/build"

test -f "${PREFIX}/include/ql/quantlib.hpp"
test -f "${PREFIX}/lib/libQuantLib.a" -o -f "${PREFIX}/lib64/libQuantLib.a"

echo "==> QuantLib v${QL_VERSION} pre-baked successfully at ${PREFIX}"
