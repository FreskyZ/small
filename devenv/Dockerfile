
# // need 1 generic root shell
# // need 1 generic non root node and python environment
# // 1 generic non root code server
# // building blocks for specific non root code server
# // collect envrionment variables into ~/.nienv (non interactive env) and source it in .zshrc and use that in BASH_ENV

# // TODO a shell install script, a mirror install script, a generic root shell, a base non root shell

# base image with apt mirror and apt update
# ================================================
# docker build --target apt-base --tag my/debian .
FROM debian:13.8-slim AS apt-base
# base image https://hub.docker.com/_/debian
# source code https://github.com/debuerreotype/docker-debian-artifacts/blob/dist-amd64/trixie/Dockerfile
# if you can't notice difference for slim image, it shrinks many docs and mans, their bin and packages are same

# by the way, you don't need pipefail if no pipe used
RUN <<EORUN
set -exuo pipefail
# you need apt update to install ca-certificates package
apt-get update
apt-get install -y --no-install-recommends ca-certificates
# you need update-ca-certificates to use https mirror
update-ca-certificates
# you need mirror to smoothly run apt update and apt install commands
sed -i 's|http://deb.debian.org/debian|https://mirrors.tuna.tsinghua.edu.cn/debian|g' /etc/apt/sources.list.d/debian.sources
apt-get update
# all descendants need shell
apt-get install -y --no-install-recommends zsh
cat << 'EOCAT' > /root/add-user.sh
set -exu
groupadd --gid 1000 coal && useradd --uid 1000 --gid coal --create-home --shell /bin/zsh coal
# why do you need this
chown 1000:1000 /home/coal
EOCAT
chmod +x /root/add-user.sh
EORUN

# zsh setup
# why does omz repository contains so many unused files?
# ===============================================
# COPY --from=shell-setup /setup /home/coal/.omz
# RUN mv /home/coal/.omz/.zshrc /home/coal
# ========================================================
# docker build --target shell-setup --tag my/shell-setup .
FROM debian:13.8-slim AS shell-setup

# git clone git@github.com:ohmyzsh/ohmyzsh
# tar cJf ohmyzsh.tar.xz -C ./ohmyzsh .
ADD --chown=0 ohmyzsh.tar.xz /setup

RUN <<EORUN
set -exu
cd /setup
# clear
rm -rf .git
rm -rf .github
rm -rf .devcontainer
rm -rf templates
rm -rf themes
# recreate themes folder in case some code relies on it exist
mkdir themes
rm CODE_OF_CONDUCT.md
rm CONTRIBUTING.md
rm LICENSE.txt
rm README.md
rm SECURITY.md
rm .editorconfig
rm .gitignore
rm .prettierrc
rm custom/example.zsh
rm -rf custom/plugins/example
rm custom/themes/example.zsh-theme
# select builtin plugins to use
mkdir selected-plugins
mv plugins/z selected-plugins/z
rm -rf plugins
mv selected-plugins plugins
# why do z have this large image file?
rm -rf plugins/z/img
rm plugins/z/LICENSE
rm plugins/z/MANUAL.md
rm plugins/z/README.md
# my theme
cat <<'EOCAT' > custom/themes/mytheme.zsh-theme
PROMPT="[%{$fg_bold[black]%}%n@%m%{$reset_color%}:%{$fg_bold[blue]%}%~%{$reset_color%}]%{$fg[green]%}
%(?,🐋😘,🐋💔) %# %{$reset_color%}"
RPROMPT='%(?,,%{$fg[red]%}%?!%{$reset_color%}) %{$fg[green]%}%* %D%{$reset_color%}'
EOCAT
# my direnv plugin
mkdir custom/plugins/mydirenv
cat <<'EOCAT' > custom/plugins/mydirenv/mydirenv.plugin.zsh
load_envrc() {
    if [[ -f "./.envrc" ]]; then
        source ./.envrc
    fi
}
autoload -U add-zsh-hook
add-zsh-hook chpwd load_envrc
EOCAT
# create .zshrc
# the default template of .zshrc is long, but only contains 4 important lines
# see minimized version https://github.com/ohmyzsh/ohmyzsh/blob/master/templates/minimal.zshrc
cat <<'EOCAT' > .zshrc
# why do you need this
export LANG=C.UTF-8
export LC_ALL=C.UTF-8
export ZSH="$HOME/.omz"
ZSH_THEME="mytheme"
# disable auto update
zstyle :omz:update mode disabled
plugins=(z mydirenv)
source $ZSH/oh-my-zsh.sh
alias cls="clear"
alias sl="ls -hlLF --group-directories-first"
# share env between non interactive environment
[ -f "/etc/non-interactive-env" ] && source /etc/non-interactive-env || true
EOCAT
EORUN

# basic root shell for all kinds of work
# ============================================
# docker build --target shell --tag my/shell .
FROM apt-base AS shell

COPY --from=shell-setup /setup /root/.omz
RUN mv /root/.omz/.zshrc /root

WORKDIR /root
ENTRYPOINT ["/bin/zsh"]

# alternative operations
# - in case you need ubuntu, why will you need ubuntu? oh, when using cuda
#   sed -i 's|http://archive.ubuntu.com/ubuntu/|https://mirrors.tuna.tsinghua.edu.cn/ubuntu|g' /etc/apt/sources.list.d/ubuntu.sources
# - apk mirror in case you need
#   cat <<'EOCAT' > /etc/apk/repositories
#   https://mirrors.aliyun.com/alpine/v3.24/main
#   https://mirrors.aliyun.com/alpine/v3.24/community
#   EOCAT
# - apk mirror in convenient 2 one liners in case you need
#   echo https://mirrors.aliyun.com/alpine/v3.24/main > /etc/apk/repositories
#   echo https://mirrors.aliyun.com/alpine/v3.24/community >> /etc/apk/repositories
# - edit passwd file in case you don't have chsh
#   sed -i 's#^\(root:[^:]*:[^:]*:[^:]*:[^:]*:[^:]*:\).*#\1/bin/zsh#' /etc/passwd

# =================================================
# COPY --from=node-setup /setup/ /usr/local/
# RUN /usr/local/setup.sh && rm /usr/local/setup.sh
# ======================================================
# docker build --target node-setup --tag my/node-setup .
FROM debian:13.8-slim AS node-setup
# according to node official image https://hub.docker.com/_/node
# source code https://github.com/nodejs/docker-node/blob/main/26/trixie-slim/Dockerfile
# the build process simply download and decompress and remove some unnecessary large files

# https://nodejs.org/dist
# https://nodejs.org/dist/v26.14.0/node-v26.14.0-linux-x64.tar.xz
ADD node-v26.15.1-linux-x64.tar.xz /extract

RUN <<EORUN
set -exu
mv /extract/node-v26.15.1-linux-x64 /setup
rm -rf /setup/share
rm /setup/README.md /setup/LICENSE /setup/CHANGELOG.md
# remove not used different arch include files, reduce 10m image size, 70m disk size in container
for dir in /setup/include/node/openssl/archs/*/
do
  if [ $dir != '/setup/include/node/openssl/archs/linux-x86_64/' ]; then
    rm -rf $dir
  fi
done
cat <<'EOCAT' > /setup/setup.sh
set -ex
# libatomic is runtime dependency
apt-get install -y --no-install-recommends libatomic1
# update self to avoid duplicate npm self outdated warning message in every container
npm install -g npm@latest
EOCAT
chmod +x /setup/setup.sh
EORUN

# =======================================================
# COPY --from=python-setup /uv-bin/ /bin/
# COPY --from=python-setup /python-setup/ /python-setup/
# RUN /python-setup/setup.sh && rm /python-setup/setup.sh
# ==========================================================
# docker build --target python-setup --tag my/python-setup .
FROM debian:13.8-slim AS python-setup

# https://github.com/astral-sh/uv/releases
ADD uv-x86_64-unknown-linux-gnu.tar.gz /uv-extract
# not this, why do you want to download simple 2 executable files by docker
# while they are directly available in github release standalone archive file?
# COPY --from=ghcr.io/astral-sh/uv:0.13.13 /uv /uvx /uv-extract/

RUN <<EORUN
set -exu
mv /uv-extract/uv-x86_64-unknown-linux-gnu /uv-bin
# use this to specify python install location
# uv cache still at ~/.cache/uv, python bin (the symlink into python install dir) still at ~/.local/bin
# but after deploy, with correct UV_PYTHON_INSTALL_DIR,
# run uv python list successfully lists installed python
# run uv run python successfully without adding the python binary symlink
UV_PYTHON_INSTALL_DIR=/python-setup /uv-bin/uv python install 3.15.3
# put this in /python-setup dir in case there is already install.sh or setup.sh in /bin
cat <<'EOCAT' > /python-setup/setup.sh
set -exu
ln -s /python-setup/cpython-3.15.3-linux-x86_64-gnu/bin/python3.15 /bin/python
echo 'export UV_PYTHON_INSTALL_DIR=/python-setup' >> /etc/non-interactive-env
EOCAT
chmod +x /python-setup/setup.sh
EORUN

RUN <<EORUN
set -exu
cat <<'EOCAT' > /etc/uv.toml
# setup mirror, https://mirrors.tuna.tsinghua.edu.cn/help/pypi/
[[index]]
url = "https://mirrors.tuna.tsinghua.edu.cn/pypi/web/simple"
default = true
EOCAT
EORUN

# ===================================================
# COPY --from=rust-setup /rust-setup/ /rust-setup/
# RUN /rust-setup/setup.sh && rm /rust-setup/setup.sh
# =============================================================
# cargo download cache: -v somewhere:/rust-setup/cargo/registry
# ======================================================
# docker build --target rust-setup --tag my/rust-setup .
FROM debian:13.8-slim AS rust-setup
# TODO build from source will be very cool
# https://rustc-dev-guide.rust-lang.org/building/how-to-build-and-run.html

# the standalone installers are large and not include rustup and rust-analyzer, 
# https://forge.rust-lang.org/infra/other-installation-methods.html#standalone-installers
# so need rustup-init
# document https://rust-lang.github.io/rustup/installation/other.html#manual-installation
# download https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init
ADD rustup-init /

RUN <<EORUN
set -ex
mkdir /rust-setup
chmod +x /rustup-init
# # with this no toolchain is installed, while .bashrc edited and
# # ~/.cargo is created with cargo, etc. binaries symlink to rustup executable file
# RUSTUP_HOME=/rust-setup/rustup /rustup-init -y --default-toolchain=none
# # with this no toolchain is installed, .bashrc and other files in ~ not edited,
# # /rust-setup/cargo created with cargo, etc. binaries symlink to rustup executable file,
# # by the way, rustup executable file is in /rust-setup/cargo/bin, not /rustup-setup/rustup
# # by the way, without installing any toolchain this command takes literally no time
# RUSTUP_HOME=/rust-setup/rustup CARGO_HOME=/rust-setup/cargo /rustup-init -y --default-toolchain=none --no-modify-path
RUSTUP_HOME=/rust-setup/rustup CARGO_HOME=/rust-setup/cargo /rustup-init --profile minimal --no-modify-path -y
# minimal profile don't include clippy, while default profile also include rustfmt and rust-docs that I don't use
RUSTUP_HOME=/rust-setup/rustup CARGO_HOME=/rust-setup/cargo /rust-setup/cargo/bin/rustup component add clippy
cat <<'EOCAT' > /rust-setup/setup.sh
set -ex
# install native linker
apt-get install -y --no-install-recommends build-essential
echo 'export RUSTUP_HOME=/rust-setup/rustup' >> /etc/non-interactive-env
echo 'export CARGO_HOME=/rust-setup/cargo' >> /etc/non-interactive-env
echo 'export PATH=/rust-setup/cargo/bin:$PATH' >> /etc/non-interactive-env
EOCAT
chmod +x /rust-setup/setup.sh
EORUN

RUN <<EORUN
set -ex
cat <<'EOCAT' > /rust-setup/config-example.toml
# setup mirror, add these to project level .cargo/config.toml
# https://mirrors.tuna.tsinghua.edu.cn/help/crates.io-index.git/
[source.crates-io]
replace-with = 'mirror'
[source.mirror]
registry = "https://mirrors.tuna.tsinghua.edu.cn/git/crates.io-index.git"
EOCAT
EORUN

# =======================================
# ENV CODE_SERVER_CONFIG=/code/config.yml
# COPY --from=code-setup /code/ /code/
# COPY --from=code-setup /vscode-user-data/ /vscode-user-data/
# RUN /code/setup.sh && rm /code/setup.sh
# ======================================================
# docker build --target code-setup --tag my/code-setup .
FROM debian:13.8-slim AS code-setup

# https://github.com/coder/code-server/releases
ADD code-server-4.151.0-linux-amd64.tar.gz /

# why is there no config reference in official document?
# config file schema is generally consistent with code-server --help
# source code is in code-server/src/node/cli.ts
# 我草 Object.entries(config).map(([optName, opt]) => { if (opt === true) { return `--${optName}` }
#      else if (Array.isArray(opt)) { return opt.map((o) => `--${optName}=${o}`) } return `--${optName}=${opt}` }).flat()
# this means config file entries are appended double - and treat as command line arguments
# this also means config entries are generally flat and suitable for later append in concrete images
RUN <<EORUN
set -ex
mv /code-server-4.151.0-linux-amd64 /code
cat <<'EOCAT' > /code/config.yml
bind-addr: 0.0.0.0:2633
auth: none
cert: false
disable-telemetry: true
disable-update-check: true
app-name: super-local-vscode
user-data-dir: /vscode-user-data
EOCAT
cat <<'EOCAT' > /code/setup.sh
set -ex
apt-get install -y --no-install-recommends git
# no need for this, code-server cli is not used
# echo 'export CODE_SERVER_CONFIG=/code/config.yml' >> /etc/non-interactive-env
# echo 'export PATH=/code/bin:$PATH' >> /etc/non-interactive-env
EOCAT
chmod +x /code/setup.sh
EORUN

ENV CODE_SERVER_CONFIG=/code/config.yml
# shared global settings
ADD vscode-settings.json /vscode-user-data/User/settings.json
# shared appearance extensions, and some other extensions by the way
ADD GitHub.github-vscode-theme-6.6.1.vsix \
  PKief.material-icon-theme-5.41.0.vsix \
  rust-lang.rust-analyzer-0.4.3143@linux-x64.vsix \
  /code/offline-extensions/

RUN <<EORUN
set -ex
/code/bin/code-server --install-extension /code/offline-extensions/GitHub.github-vscode-theme-6.6.1.vsix
/code/bin/code-server --install-extension /code/offline-extensions/PKief.material-icon-theme-5.41.0.vsix
EORUN

# example node + python image,
# also because they are frequently chosen at the same time for quick small projects
# run: generic script RUNning environment
# ====================================================
# docker build --target node-and-python --tag my/run .
FROM apt-base AS node-and-python
# node
COPY --from=node-setup /setup/ /usr/local/
RUN /usr/local/setup.sh && rm /usr/local/setup.sh
# python
COPY --from=python-setup /uv-bin/ /bin/
COPY --from=python-setup /python-setup/ /python-setup/
RUN /python-setup/setup.sh && rm /python-setup/setup.sh
# non root user
RUN /root/add-user.sh && rm /root/add-user.sh
COPY --from=shell-setup /setup /home/coal/.omz
RUN chown -R coal:coal /home/coal/.omz && mv /home/coal/.omz/.zshrc /home/coal
USER coal
WORKDIR /home/coal
ENTRYPOINT ["/bin/zsh"]
# node --version
# npm --version
# uv --version
# python --version

# example plain rust image
# ==========================================
# docker build --target rust --tag my/rust .
FROM apt-base AS rust
# rust
COPY --from=rust-setup /rust-setup/ /rust-setup/
RUN /rust-setup/setup.sh && rm /rust-setup/setup.sh
# non root user
RUN /root/add-user.sh && rm /root/add-user.sh
COPY --from=shell-setup /setup /home/coal/.omz
RUN chown -R coal:coal /home/coal/.omz && mv /home/coal/.omz/.zshrc /home/coal
USER coal
WORKDIR /home/coal
ENTRYPOINT ["/bin/zsh"]
# rustup --version
# rustup toolchain list
# cargo --version
# rustc --version
# rustup component list --installed
# cargo clippy --version

# example generic code server
# ==========================================
# docker build --target code --tag my/code .
# docker run -d --rm --name xxxx-code1 --network host -h XXXX-CODE -v somerepo:/work my/code /work --bind-addr=0.0.0.0:2634
FROM apt-base AS code
# code-server
ENV CODE_SERVER_CONFIG=/code/config.yml
COPY --from=code-setup /code/ /code/
COPY --from=code-setup /vscode-user-data/ /vscode-user-data/
RUN /code/setup.sh && rm /code/setup.sh
# non root user
RUN /root/add-user.sh && rm /root/add-user.sh && chown -R coal:coal /vscode-user-data
COPY --from=shell-setup /setup /home/coal/.omz
RUN chown -R coal:coal /home/coal/.omz && mv /home/coal/.omz/.zshrc /home/coal
USER coal
ENTRYPOINT ["/code/bin/code-server"]

# additional topics that cannot decide where to put
# cargo install tokei
# cargo install ripgrep
# apt-get install -y --no-install-recommends unrar p7zip-full
# use ssh key to run git: docker run -it --rm --name git1 -v "$SSH_AUTH_SOCK:/ssh-agent" -e SSH_AUTH_SOCK=/ssh-agent my/shell
#   use ssh-agent private-key-path to explicitly add the key without running git on host
