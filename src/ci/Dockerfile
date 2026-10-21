# All application build dependencies live beside the source, outside template tools.
FROM fedora:44@sha256:43b29f65a41eb9c35e1cd5323e3bdf3b655c2357a9f4f1ff2f9c2798e5045d80 AS environment
RUN dnf install -y gcc gcc-c++ clang lld make cmake ninja-build pkgconf-pkg-config \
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
COPY . src/
ENV CARGO_TARGET_DIR=/workspace/build/target CARGO_BUILD_JOBS=2
RUN cargo --config src/cargo/config.toml fmt --manifest-path src/cargo/Cargo.toml --all --check
RUN cargo --config src/cargo/config.toml test --locked --manifest-path src/cargo/Cargo.toml --workspace
RUN cargo --config src/cargo/config.toml clippy --locked --manifest-path src/cargo/Cargo.toml --workspace --all-targets -- -D warnings
RUN cargo --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml --release --bin desktop-companion
FROM environment AS plasma-build
WORKDIR /workspace
COPY plasma/ src/plasma/
RUN cmake -S src/plasma -B build/plasma -G Ninja -DCMAKE_BUILD_TYPE=Release \
    && cmake --build build/plasma --parallel 2

FROM scratch AS distribution
COPY --from=rust-build /workspace/build/target/release/desktop-companion /bin/desktop-companion
COPY --from=plasma-build /workspace/build/plasma/companion-cursor /bin/companion-cursor
COPY --from=plasma-build /workspace/build/plasma/package /plasma/package
