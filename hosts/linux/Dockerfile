# Application container recipe; repository root is the build context.
# Dual-miss cache verification key marker.
FROM fedora:44@sha256:43b29f65a41eb9c35e1cd5323e3bdf3b655c2357a9f4f1ff2f9c2798e5045d80 AS environment
RUN dnf install -y gcc gcc-c++ clang lld make cmake ninja-build pkgconf-pkg-config \
    curl ca-certificates git wayland-devel libxkbcommon-devel systemd-devel \
    alsa-lib-devel mesa-libEGL-devel qt6-qtbase-devel qt6-qtdeclarative-devel \
    && dnf clean all
FROM environment AS toolchain
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
ENV PATH="/opt/cargo/bin:${PATH}"
RUN dnf install -y qt6-qtsvg-devel yaml-cpp-devel extra-cmake-modules kwin-devel layer-shell-qt-devel kdecoration-devel libepoxy-devel libdrm-devel vulkan-loader-devel kf6-kconfig-devel kf6-ki18n-devel kf6-kcolorscheme-devel kf6-kwindowsystem-devel \
    && dnf clean all \
    && curl --fail --location --retry 3 https://sh.rustup.rs -o /tmp/rustup-init.sh \
    && sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain 1.98.0 \
    && rustup component add rustfmt clippy \
    && rustup toolchain install 1.99.0 --profile minimal \
    && rm /tmp/rustup-init.sh
WORKDIR /workspace

FROM environment AS rust-source
ARG TARGETARCH
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
ENV PATH="/opt/cargo/bin:${PATH}"
RUN curl --fail --location --retry 3 https://sh.rustup.rs -o /tmp/rustup-init.sh \
    && sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain 1.98.0 \
    && rustup component add rustfmt clippy \
    && rm /tmp/rustup-init.sh
WORKDIR /workspace
COPY source/ source/
COPY hosts/ hosts/
COPY plugins/ plugins/
COPY content/ content/
ENV CARGO_TARGET_DIR=/workspace/build/temp/cargo CARGO_BUILD_JOBS=2
FROM rust-source AS rust-build
RUN cargo --config source/cargo/config.toml fmt --manifest-path source/cargo/Cargo.toml --all --check \
    && find hosts -path '*/runtime/mod.rs' -type f -exec rustfmt --edition 2024 --check {} +
RUN --mount=type=cache,id=desktop-companion-cargo-release-${TARGETARCH},target=/workspace/build/temp/cargo,sharing=locked \
    cargo --config source/cargo/config.toml test --locked --manifest-path source/cargo/Cargo.toml --workspace --release \
    && cargo --config source/cargo/config.toml clippy --locked --manifest-path source/cargo/Cargo.toml --workspace --all-targets --release -- -D warnings \
    && cargo --config source/cargo/config.toml build --locked --manifest-path source/cargo/Cargo.toml --release --bin desktop-companion \
    && mkdir -p build/results/bin \
    && cp build/temp/cargo/release/desktop-companion build/results/bin/desktop-companion
FROM rust-source AS management-build
WORKDIR /workspace
RUN dnf install -y qt6-qtsvg-devel yaml-cpp-devel extra-cmake-modules kwin-devel layer-shell-qt-devel kdecoration-devel libepoxy-devel libdrm-devel vulkan-loader-devel kf6-kconfig-devel kf6-ki18n-devel kf6-kcolorscheme-devel kf6-kwindowsystem-devel && dnf clean all \
    && rustup toolchain install 1.99.0 --profile minimal
COPY source/qt/ source/qt/
COPY content/ content/
COPY dependencies/vendor/liquid-rust/ dependencies/vendor/liquid-rust/
RUN cmake -S source/qt -B build/temp/qt-release -G Ninja -DCMAKE_BUILD_TYPE=Release -DDC_BUILD_KWIN_GLASS=ON \
    && cmake --build build/temp/qt-release --parallel 2 \
    && ctest --test-dir build/temp/qt-release --output-on-failure \
    && cmake -S source/qt -B build/temp/qt-release -DBUILD_TESTING=OFF \
    && cmake --build build/temp/qt-release --parallel 2 \
    && cmake --install build/temp/qt-release --prefix /workspace/build/results --component management \
    && cmake --install build/temp/qt-release --prefix /workspace/build/results --component setup

FROM environment AS plasma-build
WORKDIR /workspace
COPY hosts/linux/runtime/plasma/ hosts/linux/runtime/plasma/
COPY content/icons/icon.png content/icons/icon.png
RUN cmake -S hosts/linux/runtime/plasma -B build/temp/cmake/plasma -G Ninja -DCMAKE_BUILD_TYPE=Release \
    && cmake --build build/temp/cmake/plasma --parallel 2

FROM scratch AS distribution
COPY --from=rust-build /workspace/build/results/bin/desktop-companion /bin/desktop-companion
COPY --from=management-build /workspace/build/results/bin/ /bin/
COPY --from=management-build /workspace/build/results/desktop-companion-setup /desktop-companion-setup
COPY --from=management-build /workspace/build/results/share/ /share/
COPY --from=plasma-build /workspace/build/temp/cmake/plasma/companion-cursor /bin/companion-cursor
COPY --from=plasma-build /workspace/build/temp/cmake/plasma/package /plasma/package

COPY --chmod=755 hosts/linux/runtime/plasma/control.sh /bin/desktop-companion-control
