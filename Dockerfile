FROM node:24-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1.100-alpine AS server
WORKDIR /app
# Build the dependencies on their own so source changes do not rebuild them.
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs && cargo build --release --locked && rm -rf src
COPY server/src ./src
COPY server/migrations ./migrations
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

FROM alpine:3.24
RUN adduser -D -H -u 1000 engramstack && mkdir -p /cache /music && chmod 0777 /cache
COPY --from=server /app/target/release/engramstack /usr/local/bin/engramstack
COPY --from=web /web/dist /app/web
# Starts as root and at once becomes the owner of the music directory; see identity.rs.
EXPOSE 25282
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s \
  CMD wget -qO /dev/null http://127.0.0.1:25282/api/health || exit 1
CMD ["engramstack"]
