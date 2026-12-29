# The image holds the static kubesmith binary on the distroless static base.
# The build context is the directory image/. It holds one directory for each
# architecture, for example image/amd64/kubesmith and image/arm64/kubesmith.
# The base has the user nonroot (65532), the home /home/nonroot, /tmp,
# CA certificates and time zone data, and no shell.
FROM gcr.io/distroless/static-debian13:nonroot
ARG TARGETARCH
COPY ${TARGETARCH}/kubesmith /kubesmith

# The base sets no HOME. The kubeconfig lookup reads $HOME/.kube/config.
ENV HOME=/home/nonroot
USER 65532:65532
EXPOSE 8820

ENTRYPOINT ["/kubesmith"]
# Inside a container the server must listen on all interfaces of the container.
# The host side decides the exposure, for example -p 127.0.0.1:8820:8820.
CMD ["--web", "--listen", "0.0.0.0:8820"]
