# ?syntax=docker/dockerfile:1

# build minimal omz, why does omz repository contains so many not used files?
# - this stage build a /build directory without unnecessary files and with necessary files
# - does not contain the zsh program, need package manager and install
FROM alpine:3.25.0 AS ohmyzsh-build

# git clone git@github.com:ohmyzsh/ohmyzsh
# tar cJf ohmyzsh.tar.xz -C ./ohmyzsh .
ADD --chown=0 ohmyzsh.tar.xz /build

RUN <<EORUN
set -ex
cd /build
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
EOCAT
EORUN

# ============================================
# basic shell experience
# docker build --target shell --tag my/shell .
# occassionally update packages: docker build --no-cache --target shell --tag my/shell .
# use ssh key to run git: docker run -it --rm --name git1 -v "$SSH_AUTH_SOCK:/ssh-agent" -e SSH_AUTH_SOCK=/ssh-agent my/shell
#   use ssh-agent private-key-path to explicitly add the key without running git on host
FROM debian:13.8-slim AS shell
# base image https://hub.docker.com/_/debian
# source code https://github.com/debuerreotype/docker-debian-artifacts/blob/dist-amd64/trixie/Dockerfile
# if you can't notice difference for slim image, it shrinks many docs and mans, their bin and packages are same

COPY --from=ohmyzsh-build /build /root/.omz

RUN <<EORUN
set -ex
# you need apt update to install ca-certificates package
apt-get update
apt-get install -y --no-install-recommends ca-certificates
# you need update-ca-certificates to use https mirror
update-ca-certificates
# you need mirror to smoothly run apt update and apt install commands
sed -i 's|http://deb.debian.org/debian|https://mirrors.tuna.tsinghua.edu.cn/debian|g' /etc/apt/sources.list.d/debian.sources
apt-get update
# install zsh
apt-get install -y --no-install-recommends zsh
chsh -s /bin/zsh
# deploy .zshrc
mv /root/.omz/.zshrc /root
EORUN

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

# try dev container's feature/install script pattern
# =====================================================
# COPY --from=installers /node-install/ /usr/local/
# RUN /usr/local/install.sh && rm /usr/local/install.sh
FROM my/shell AS node-installer
# according to node official image https://hub.docker.com/_/node
# source code https://github.com/nodejs/docker-node/blob/main/26/trixie-slim/Dockerfile
# the build process simply download and decompress and remove some unnecessary large files

# https://nodejs.org/dist/v26.14.0/node-v26.14.0-linux-x64.tar.xz
ADD node-v26.14.0-linux-x64.tar.xz /extract

RUN <<EORUN
set -ex
mv /extract/node-v26.14.0-linux-x64 /install
rm -rf /install/share
rm /install/README.md /install/LICENSE /install/CHANGELOG.md
# remove not used different arch include files, reduce 10m image size, 70m disk size in container
for dir in /install/include/node/openssl/archs/*/
do
  if [ $dir != '/install/include/node/openssl/archs/linux-x86_64/' ]; then
    rm -rf $dir
  fi
done
cat <<'EOCAT' > /install/install.sh
set -ex
# libatomic is runtime dependency
apt-get install -y libatomic1
# update self to avoid duplicate npm self outdated warning message in every container
npm install -g npm@latest
EOCAT
chmod +x /install/install.sh
EORUN

# ==============================================================
# COPY --from=python-installer /uv-install/ /bin/
# COPY --from=python-installer /python-install/ /python-install/
# RUN /python-install/setup.sh && rm /python-install/setup.sh
FROM my/shell AS python-installer

# https://github.com/astral-sh/uv/releases
ADD uv-x86_64-unknown-linux-gnu.tar.gz /uv-extract
# not this, why do you want to download simple 2 executable files by docker
# while they are directly available in github release standalone archive file?
# COPY --from=ghcr.io/astral-sh/uv:0.13.13 /uv /uvx /uv-extract/

RUN <<EORUN
set -ex
mv /uv-extract/uv-x86_64-unknown-linux-gnu /uv-install
# use this to specify python install location
# uv cache still at ~/.cache/uv, python bin (the symlink into python install dir) still at ~/.local/bin
# but after deploy, with correct UV_PYTHON_INSTALL_DIR,
# run uv python list successfully lists installed python
# run uv run python successfully without adding the python binary symlink
UV_PYTHON_INSTALL_DIR=/python-install /uv-install/uv python install 3.15.2
# put this in /python-install dir in case there is already install.sh or setup.sh in /bin
# call thi setup.sh because this is only setting up env var and shell, but not installing something
cat <<'EOCAT' > /python-install/setup.sh
set -ex
echo 'export UV_PYTHON_INSTALL_DIR=/python-install' >> /root/.zshrc
EOCAT
chmod +x /python-install/setup.sh
EORUN

# ========================================================
# COPY --from=rust-installer /rust-install/ /rust-install/
# RUN /rust-install/setup.sh && rm /rust-install/setup.sh
FROM my/shell AS rust-installer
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
mkdir /rust-install
chmod +x /rustup-init
# # with this no toolchain is installed, while .bashrc edited and
# # ~/.cargo is created with cargo, etc. binaries symlink to rustup executable file
# RUSTUP_HOME=/rust-install/rustup /rustup-init -y --default-toolchain=none
# # with this no toolchain is installed, .bashrc and other files in ~ not edited,
# # /rust-install/cargo created with cargo, etc. binaries symlink to rustup executable file,
# # by the way, rustup executable file is in /rust-install/cargo/bin, not /rustup-install/rustup
# # by the way, without installing any toolchain this command takes literally no time
# RUSTUP_HOME=/rust-install/rustup CARGO_HOME=/rust-install/cargo /rustup-init -y --default-toolchain=none --no-modify-path
RUSTUP_HOME=/rust-install/rustup CARGO_HOME=/rust-install/cargo /rustup-init --profile minimal --no-modify-path -y
# minimal profile don't include clippy, while default profile also include rustfmt and rust-docs that I don't use
RUSTUP_HOME=/rust-install/rustup CARGO_HOME=/rust-install/cargo /rust-install/cargo/bin/rustup component add clippy
cat <<'EOCAT' > /rust-install/setup.sh
set -ex
# install native linker
apt-get install -y --no-install-recommends build-essential
echo 'export RUSTUP_HOME=/rust-install/rustup' >> /root/.zshrc
echo 'export CARGO_HOME=/rust-install/cargo' >> /root/.zshrc
echo 'export PATH=/rust-install/cargo/bin:$PATH' >> /root/.zshrc
EOCAT
chmod +x /rust-install/setup.sh
EORUN

RUN <<EORUN
set -ex
cat <<'EOCAT' > /rust-install/config-example.toml
# setup mirror, add these to project level .cargo/config.toml
# https://mirrors.tuna.tsinghua.edu.cn/help/crates.io-index.git/
[source.crates-io]
replace-with = 'mirror'
[source.mirror]
registry = "https://mirrors.tuna.tsinghua.edu.cn/git/crates.io-index.git"
EOCAT
EORUN

# ========================================
# COPY --from=code-installer /code/ /code/
# COPY --from=code-installer /vscode-user-data/ /vscode-user-data/
# RUN /code/setup.sh && rm /code/setup.sh
FROM my/shell AS code-installer

# https://github.com/coder/code-server/releases
ADD code-server-4.146.0-linux-amd64.tar.gz /

# why is there no config reference in official document?
# config file schema is generally consistent with code-server --help
# source code is in code-server/src/node/cli.ts
# 我草 Object.entries(config).map(([optName, opt]) => { if (opt === true) { return `--${optName}` }
#      else if (Array.isArray(opt)) { return opt.map((o) => `--${optName}=${o}`) } return `--${optName}=${opt}` }).flat()
# this means config file entries are appended double - and treat as command line arguments
# this also means config entries are generally flat and suitable for later append in concrete images
RUN <<EORUN
set -ex
mv /code-server-4.146.0-linux-amd64 /code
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
echo 'export CODE_SERVER_CONFIG=/code/config.yml' >> /root/.zshrc
echo 'export PATH=/code/bin:$PATH' >> /root/.zshrc
EOCAT
chmod +x /code/setup.sh
EORUN

# default settings
# color theme and icon theme is shared between all concrete images
ADD GitHub.github-vscode-theme-6.4.1.vsix PKief.material-icon-theme-5.41.0.vsix /
RUN <<EORUN
set -ex
# here don't have path and code-server-config env var
CODE_SERVER_CONFIG=/code/config.yml /code/bin/code-server --install-extension /GitHub.github-vscode-theme-6.4.1.vsix
rm /GitHub.github-vscode-theme-6.4.1.vsix
CODE_SERVER_CONFIG=/code/config.yml /code/bin/code-server --install-extension /PKief.material-icon-theme-5.41.0.vsix
rm /PKief.material-icon-theme-5.41.0.vsix
# basic settings, this mean later change to this file need jq
mkdir -p /vscode-user-data/User
cat <<'EOCAT' > /vscode-user-data/User/settings.json
{
    "editor.minimap.enabled": false,
    "editor.guides.bracketPairs": "active",
    "editor.fontFamily": "Cascadia Code, 'Courier New', monospace",
    "editor.fontLigatures": true,
    "editor.autoClosingBrackets": "beforeWhitespace",
    "editor.unicodeHighlight.nonBasicASCII": false,
    "editor.unicodeHighlight.ambiguousCharacters": false,
    "editor.inlayHints.enabled": "offUnlessPressed",
    "editor.tabCompletion": "on",
    "editor.inlineSuggest.enabled": false,
    "diffEditor.ignoreTrimWhitespace": true,
    "workbench.colorTheme": "Dark 2026",
    "workbench.iconTheme": "material-icon-theme",
    "workbench.editor.wrapTabs": true,
    "workbench.layoutControl.enabled": false,
    "workbench.list.smoothScrolling": true,
    "workbench.tree.renderIndentGuides": "always",
    "workbench.editor.empty.hint": "hidden",
    "workbench.activityBar.location": "top",
    "workbench.secondarySideBar.defaultVisibility": "hidden",
    "window.menuBarVisibility": "classic",
    "window.commandCenter": false,
    "window.title": "${dirty}${activeEditorMedium}${separator}${rootName}${separator}git:${activeRepositoryBranchName}${separator}${appName}",
    "explorer.fileNesting.enabled": true,
    "explorer.fileNesting.expand": false,
    "explorer.fileNesting.patterns": {
        "Cargo.toml": "Cargo.lock",
        "pyproject.toml": "uv.lock, .python-version"
    },
    "emmet.showExpandedAbbreviation": "never",
    "extensions.ignoreRecommendations": true,
    "git.ignoreMissingGitWarning": true,
    "js/ts.tsserver.log": "off",
    "js/ts.preferences.preferTypeOnlyAutoImports": true,
    "git.openRepositoryInParentFolders": "never",
    "update.mode": "manual"
}
EOCAT
EORUN

# ====================================================
# docker build --target rust-code --tag my/rust-code .
# # no .zshrc here if you forget
# # don't forget CARGO_CACHE_DIR for rust projects
# docker run -it --rm --name rust-code1 --network host -h CODE -v .:/work -v -v $CARGO_DOWNLOAD_CACHE:/rust-install/cargo/registry -e CODE_SERVER_CONFIG=/code/config.yml --entrypoint /code/bin/code-server my/rust-code /work/huan
FROM my/shell AS rust-code

COPY --from=rust-installer /rust-install/ /rust-install/
COPY --from=code-installer /code/ /code/
COPY --from=code-installer /vscode-user-data/ /vscode-user-data/
ADD rust-lang.rust-analyzer-0.4.3143@linux-x64.vsix /

RUN <<EORUN
set -ex
/rust-install/setup.sh && rm /rust-install/setup.sh
/code/setup.sh && rm /code/setup.sh
CODE_SERVER_CONFIG=/code/config.yml /code/bin/code-server --install-extension /rust-lang.rust-analyzer-0.4.3143@linux-x64.vsix && rm /rust-lang.rust-analyzer-0.4.3143@linux-x64.vsix
apt-get install -y git jq
jq '. + { "editor.semanticTokenColorCustomizations": { "enabled": "true", "rules": { "*.mutable": { "underline": false } } } }' /vscode-user-data/User/settings.json > /tmp/settings.json && mv /tmp/settings.json /vscode-user-data/User/settings.json
EORUN

# node + python because they are frequently choosen at the same time for quick small projects
# run: generic script RUNning environment
# ====================================================
# docker build --target node-and-python --tag my/run .
FROM my/shell AS node-and-python

COPY --from=node-installer /install/ /usr/local/
RUN /usr/local/install.sh && rm /usr/local/install.sh
COPY --from=python-installer /uv-install/ /bin/
COPY --from=python-installer /python-install/ /python-install/
RUN /python-install/setup.sh && rm /python-install/setup.sh

# node --version
# npm --version
# uv --version
# uv run python --version

# ==========================================
# docker build --target rust --tag my/rust .
FROM my/shell AS rust

COPY --from=rust-installer /rust-install/ /rust-install/
RUN /rust-install/setup.sh && rm /rust-install/setup.sh

# rustup --version
# rustup toolchain list
# cargo --version
# rustc --version
# rustup component list --installed
# cargo clippy --version
# TODO is rust-analyzer needed in this installation?

# TODO are these rust feature or code-server feature or shell feature?
# RUN <<EORUN
# set -ex
# cargo install tokei
# cargo install ripgrep
# EORUN

# ========================================
# extract zip, 7z and rar
# docker build --target zip --tag my/zip .
# usage:
# mkdir ~/zipwork
# docker run -it --rm --name zip1 -v ~/zipwork:/work my/zip
# run `7z x filename.7z` or `unrar x filename.rar`
FROM my/shell AS zip
RUN apt-get install -y --no-install-recommends unrar p7zip-full
WORKDIR /work
