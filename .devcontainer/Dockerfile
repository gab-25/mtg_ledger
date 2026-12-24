# Build environment for MTG Ledger: same Fedora release as the host (Bluefin 45), so binaries built here link the same
# system libraries and run directly on the host.
FROM registry.fedoraproject.org/fedora:45

RUN dnf install -y \
        gcc gcc-c++ make pkgconf-pkg-config git file curl wget \
        webkit2gtk4.1-devel gtk3-devel libsoup3-devel openssl-devel \
        libappindicator-gtk3-devel librsvg2-devel \
        nodejs npm \
        rpm-build \
    && dnf clean all

# A non-root user with the host user's uid, so files written in the workspace keep the right owner.
ARG USERNAME=dev
ARG USER_UID=1000
RUN useradd --uid "${USER_UID}" --create-home --shell /bin/bash "${USERNAME}" \
    && install -d -m 0700 -o "${USERNAME}" -g "${USERNAME}" /tmp/runtime-dev
USER ${USERNAME}

ENV CARGO_HOME=/home/${USERNAME}/.cargo \
    RUSTUP_HOME=/home/${USERNAME}/.rustup \
    PATH=/home/${USERNAME}/.cargo/bin:${PATH}

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal \
        --component clippy,rustfmt,rust-analyzer \
    && cargo install tauri-cli --version "^2" --locked \
    && rm -rf "${CARGO_HOME}/registry" \
    && mkdir -p "${CARGO_HOME}/registry" /home/${USERNAME}/.npm
# The cache volumes mounted on these two folders take their owner (dev) from the image.
