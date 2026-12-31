# migrate from devcontainer to code-server in container,
# put this file in .devcontainer to make root folder cleaner and also reasonable
# because code-server based development container is also development container

# ================================================================
# docker build --target huan-code --tag my/huan-code .devcontainer
# # not --rm, so can stop and continue
# docker run -d --name huan-code1 --network host -h HUAN-CODE -v small-repo:/work -v huan-data:/data -v huan-logs:/home/coal/.local/state/huan -v cargo-download-cache:/rust-setup/cargo/registry my/huan-code
FROM my/debian AS huan-code
# rust
COPY --from=my/rust-setup /rust-setup/ /rust-setup/
RUN /rust-setup/setup.sh && rm /rust-setup/setup.sh
# python
COPY --from=my/python-setup /uv-bin/ /bin/
COPY --from=my/python-setup /python-setup/ /python-setup/
RUN /python-setup/setup.sh && rm /python-setup/setup.sh
# code-server
ENV CODE_SERVER_CONFIG=/code/config.yml
COPY --from=my/code-setup /code/ /code/
COPY --from=my/code-setup /vscode-user-data/ /vscode-user-data/
RUN /code/setup.sh && rm /code/setup.sh
# non root user
RUN /root/add-user.sh && rm /root/add-user.sh
RUN chown -R coal:coal /vscode-user-data && chown -R coal:coal /rust-setup
COPY --from=my/shell-setup /setup /home/coal/.omz
RUN chown -R coal:coal /home/coal/.omz && mv /home/coal/.omz/.zshrc /home/coal
USER coal
# additional setup
RUN <<EORUN
/code/bin/code-server --install-extension /code/offline-extensions/rust-lang.rust-analyzer-0.4.3143@linux-x64.vsix
cat <<'EOCAT' > /home/coal/huan.code-workspace
{"folders":[{"path": "/work/huan"},{"path": "/data"}],"settings":{"explorer.sortOrderLexicographicOptions": "unicode"}}
EORUN
WORKDIR /work/huan
ENTRYPOINT ["/code/bin/code-server", "/home/coal/huan.code-workspace"]

# also dsh container
# ============================================================
# docker build --target dsh-run --tag my/dsh-run .devcontainer
# docker run -d --name dsh-run1 --network host -h DSH-RUN -v dsh-home:/dsh-home -v someworkspace:/work my/dsh-run
FROM my/debian AS dsh-run
# node
COPY --from=my/node-setup /setup/ /usr/local/
RUN /usr/local/setup.sh && rm /usr/local/setup.sh
# python
COPY --from=my/python-setup /uv-bin/ /bin/
COPY --from=my/python-setup /python-setup/ /python-setup/
RUN /python-setup/setup.sh && rm /python-setup/setup.sh
# install self
ENV DSH_HOME=/dsh-home
RUN npm install -g @deepseek-ai/dsh@0.4.0-alpha.1
# ???
RUN mkdir /work
# non root user
RUN /root/add-user.sh && rm /root/add-user.sh
COPY --from=my/shell-setup /setup /home/coal/.omz
RUN chown -R coal:coal /home/coal/.omz && mv /home/coal/.omz/.zshrc /home/coal
USER coal
WORKDIR /home/coal
ENTRYPOINT ["dsh", "web", "--port", "3399", "--no-open"]

# and dsh code container
# ==============================================================
# docker build --target dsh-code --tag my/dsh-code .devcontainer
# docker run -d --name dsh-code1 --network host -h DSH-CODE -v the-repo:/repo -v dsh-home:/data my/dsh-code --bind-addr=0.0.0.0:2635
FROM my/debian AS dsh-code
# node
COPY --from=my/node-setup /setup/ /usr/local/
RUN /usr/local/setup.sh && rm /usr/local/setup.sh
# python
COPY --from=my/python-setup /uv-bin/ /bin/
COPY --from=my/python-setup /python-setup/ /python-setup/
RUN /python-setup/setup.sh && rm /python-setup/setup.sh
# code-server
ENV CODE_SERVER_CONFIG=/code/config.yml
COPY --from=my/code-setup /code/ /code/
COPY --from=my/code-setup /vscode-user-data/ /vscode-user-data/
RUN /code/setup.sh && rm /code/setup.sh
# non root user
RUN /root/add-user.sh && rm /root/add-user.sh
RUN chown -R coal:coal /vscode-user-data
COPY --from=my/shell-setup /setup /home/coal/.omz
RUN chown -R coal:coal /home/coal/.omz && mv /home/coal/.omz/.zshrc /home/coal
USER coal
# additional setup
RUN <<EORUN
cat <<'EOCAT' > /home/coal/dsh.code-workspace
{"folders":[{"path": "/repo"},{"path": "/data"}],"settings":{}}
EORUN
WORKDIR /home/coal
ENTRYPOINT ["/code/bin/code-server", "/home/coal/dsh.code-workspace"]
