# migrating to code-server from devcontainer,
# for now put Dockerfile in .devcontainer folder to make root folder cleaner,
# it is still reasonable because code-server based development container is also "devlopment container"

FROM my/shell AS code-server

COPY --from=my/rust-installer /rust-install/ /rust-install/

ENV CODE_SERVER_CONFIG=/code/config.yml
COPY --from=my/code-installer /code/ /code/
COPY --from=my/code-installer /vscode-user-data/ /vscode-user-data/

RUN <<EORUN
set -ex
/rust-install/setup.sh && rm /rust-install/setup.sh
/code/setup.sh && rm /code/setup.sh
/code/bin/code-server --install-extension /code/offline-extensions/rust-lang.rust-analyzer-0.4.3143@linux-x64.vsix
cat <<'EOCAT' > /huan.code-workspace
{"folders":[{"path": "/work/huan"},{"path": "/data"}],"settings":{"explorer.sortOrderLexicographicOptions": "unicode"}}
EOCAT
EORUN

ENTRYPOINT ["/code/bin/code-server", "/huan.code-workspace"]

# docker build --target code-server --tag my/huan-code .devcontainer
# # not --rm, so can stop and continue
# docker run -d --name huan-code1 --network host -h HUAN-CODE -v small-repo:/work -v huan-data:/data -v cargo-download-cache:/rust-install/cargo/registry my/huan-code
