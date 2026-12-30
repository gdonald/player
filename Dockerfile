FROM --platform=$BUILDPLATFORM rust:1.96-trixie AS build

ARG TRUNK_VERSION=0.21.14

RUN apt-get update && apt-get install -y gcc-x86-64-linux-gnu

RUN rustup target add wasm32-unknown-unknown x86_64-unknown-linux-gnu \
    && curl -sSfL "https://github.com/trunk-rs/trunk/releases/download/v${TRUNK_VERSION}/trunk-$(uname -m)-unknown-linux-gnu.tar.gz" \
    | tar xz -C /usr/local/bin trunk

WORKDIR /src
COPY . .

ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc

RUN cargo build --release --locked --target x86_64-unknown-linux-gnu -p player-server --bin player

RUN cd crates/client && trunk build --release --locked

FROM debian:trixie-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --no-create-home player

COPY --from=build /src/target/x86_64-unknown-linux-gnu/release/player /usr/local/bin/player
COPY --from=build /src/crates/client/dist /app/dist

ENV WEB_ROOT=/app/dist \
    PORT=3000

USER player
EXPOSE 3000

ENTRYPOINT ["player"]
CMD ["serve"]
