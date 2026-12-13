# From the repository's main folder: docker build -f crates/puffling-server/Dockerfile -t puffling-server .
FROM rust:1-slim AS source
WORKDIR /src
COPY . .

# docker build --target test …
FROM source AS test
RUN cargo test --locked -p kanban-core -p puffling-server

FROM source AS build
RUN cargo build --locked --release -p puffling-server

FROM debian:stable-slim
COPY --from=build /src/target/release/puffling-server /usr/local/bin/
ENV PUFFLING_FOLDER=/data PUFFLING_PORT=8484
USER 1000
EXPOSE 8484
ENTRYPOINT ["puffling-server"]
