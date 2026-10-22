# Application container recipe; repository root is the build context.
FROM fedora:44@sha256:43b29f65a41eb9c35e1cd5323e3bdf3b655c2357a9f4f1ff2f9c2798e5045d80 AS environment
RUN dnf install -y python3 gcc gcc-c++ clang lld make cmake ninja-build pkgconf-pkg-config \
    curl ca-certificates git wayland-devel libxkbcommon-devel systemd-devel \
    alsa-lib-devel mesa-libEGL-devel qt6-qtbase-devel qt6-qtdeclarative-devel kf6-kconfig-devel \
    && dnf clean all
FROM environment AS rust-build
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
ENV PATH="/opt/cargo/bin:${PATH}"
RUN curl --fail --location --retry 3 https://sh.rustup.rs -o /tmp/rustup-init.sh \
    && sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain 1.98.0 \
    && rustup component add rustfmt clippy \
    && rm /tmp/rustup-init.sh
WORKDIR /workspace
COPY source/ source/
COPY plugins/ plugins/
COPY assets/ assets/
ENV CARGO_TARGET_DIR=/workspace/build/temp/cargo CARGO_BUILD_JOBS=2
RUN cargo --config source/cargo/config.toml fmt --manifest-path source/cargo/Cargo.toml --all --check
RUN cargo --config source/cargo/config.toml test --locked --manifest-path source/cargo/Cargo.toml --workspace
RUN cargo clippy --config source/cargo/config.toml --locked --manifest-path source/cargo/Cargo.toml --workspace --all-targets -- -D warnings
RUN cargo --config source/cargo/config.toml build --locked --manifest-path source/cargo/Cargo.toml --release --bin desktop-companion
RUN python3 source/packaging/test_resources.py \
    && python3 source/packaging/resources.py --destination /workspace/packaged-resources
FROM environment AS plasma-build
WORKDIR /workspace
COPY source/platform/linux/plasma/ source/platform/linux/plasma/
RUN cmake -S source/platform/linux/plasma -B build/temp/cmake/plasma -G Ninja -DCMAKE_BUILD_TYPE=Release \
    && cmake --build build/temp/cmake/plasma --parallel 2

FROM scratch AS distribution
COPY --from=rust-build /workspace/build/temp/cargo/release/desktop-companion /bin/desktop-companion
COPY --from=plasma-build /workspace/build/temp/cmake/plasma/companion-cursor /bin/companion-cursor
COPY --from=plasma-build /workspace/build/temp/cmake/plasma/package /plasma/package

COPY --from=rust-build /workspace/packaged-resources /share/desktop-companion/resources

COPY --chmod=755 source/platform/linux/plasma/control.sh /bin/desktop-companion-control
