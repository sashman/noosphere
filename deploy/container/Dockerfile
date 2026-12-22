# The Noosphere image: the release's static (musl) binaries on distroless,
# running as a non-root user. Built by .github/workflows/release.yml from the
# archives it has just made, so the image holds the same, attested binaries:
#
#   bin/amd64/noosphere, bin/amd64/noosphere-mcp
#   bin/arm64/noosphere, bin/arm64/noosphere-mcp
#
# To build one locally from a release archive, unpack it into bin/<arch>/ and
#   docker build -f deploy/container/Dockerfile --platform linux/amd64 .
FROM gcr.io/distroless/static-debian12:nonroot

ARG TARGETARCH
COPY --chmod=0755 bin/${TARGETARCH}/noosphere bin/${TARGETARCH}/noosphere-mcp /usr/local/bin/
# The state folder, owned by the node's user, so a fresh Docker volume is too.
COPY --chown=65532:65532 --chmod=0700 deploy/container/state/ /var/lib/noosphere/

# The defaults in a container: the key (made on first start), the state and
# the socket on one volume at /var/lib/noosphere; the trust list and settings
# mounted read-only under /etc/noosphere. Every one is a flag or variable to
# change; the Helm chart (deploy/helm/noosphere) sets them.
ENV NOOSPHERE_STATE_DIR=/var/lib/noosphere \
    NOOSPHERE_KEY_FILE=/var/lib/noosphere/node-key \
    NOOSPHERE_TRUST=/etc/noosphere/trust/trusted-nodes \
    NOOSPHERE_SOCKET=/var/lib/noosphere/node.sock \
    NOOSPHERE_LOG_FORMAT=json \
    NOOSPHERE_HEALTH=0.0.0.0:7478 \
    NOOSPHERE_WAIT_FOR_LOCK=true \
    NOOSPHERE_NAME=org \
    NOOSPHERE_HUB=true \
    NOOSPHERE_LISTEN=0.0.0.0:7477 \
    NOOSPHERE_PERSON=platform \
    HOME=/var/lib/noosphere

VOLUME /var/lib/noosphere
USER 65532:65532
EXPOSE 7477 7478 7720
ENTRYPOINT ["/usr/local/bin/noosphere"]
CMD ["node"]
