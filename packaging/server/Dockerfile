# The sync server. Build it in the main folder of the project:
#   docker build -f packaging/server/Dockerfile -t ghcr.io/eylexander/plainshell-server .

# Any version of Rust will do. rustup gets the one in rust-toolchain.toml.
FROM rust:slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS build
ADD --checksum=sha256:3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4 \
    https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/cargo-about-0.9.3-x86_64-unknown-linux-musl.tar.gz \
    /tmp/about.tar.gz
RUN tar -xzf /tmp/about.tar.gz -C /usr/local/bin --strip-components 1 \
    cargo-about-0.9.3-x86_64-unknown-linux-musl/cargo-about
WORKDIR /source
COPY rust-toolchain.toml .
RUN rustup toolchain install
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/source/target \
    cargo build --release --locked --package plainshell-server \
    && cargo-about generate --locked --config packaging/about.toml \
        --target x86_64-unknown-linux-gnu --manifest-path crates/server/Cargo.toml \
        --output-file /licenses.html packaging/about.hbs \
    && cp target/release/plainshell-server / \
    && mkdir /data

# Only libraries, and no shell.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
LABEL org.opencontainers.image.source=https://github.com/Eylexander/plainshell \
    org.opencontainers.image.description="Keeps the encrypted vaults of Plainshell in sync" \
    org.opencontainers.image.licenses=GPL-3.0-only
COPY LICENSE /usr/share/licenses/plainshell-server/
COPY --from=build /licenses.html /usr/share/licenses/plainshell-server/library-licenses.html
COPY --from=build /plainshell-server /usr/local/bin/
# A new volume takes its owner from here.
COPY --from=build --chown=nonroot:nonroot /data /data
ENV PLAINSHELL_SERVER_DATA=/data PLAINSHELL_SERVER_LISTEN=0.0.0.0:8470
VOLUME /data
EXPOSE 8470
ENTRYPOINT ["plainshell-server"]
