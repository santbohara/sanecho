# AlmaLinux 8 has glibc 2.28, so the program also runs on older distributions.
FROM docker.io/library/almalinux@sha256:768bedc30fe0a536adb0a65d2eddb7caad364e514fbddd0ae9e026975f590342

RUN dnf install -y --setopt=install_weak_deps=False gcc fontconfig-devel file && dnf clean all

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -fsSLO https://static.rust-lang.org/rustup/archive/1.29.4/x86_64-unknown-linux-gnu/rustup-init \
 && echo "dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13  rustup-init" | sha256sum --check \
 && chmod +x rustup-init \
 && ./rustup-init -y --no-modify-path --default-toolchain none \
 && rm rustup-init

WORKDIR /src
COPY rust-toolchain.toml .
RUN rustup toolchain install \
 && cargo install --locked cargo-deb@3.8.0 cargo-generate-rpm@0.21.1

ADD --chmod=755 --checksum=sha256:ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 \
  https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage /opt/appimage/appimagetool
ADD --checksum=sha256:2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d \
  https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 /opt/appimage/runtime
