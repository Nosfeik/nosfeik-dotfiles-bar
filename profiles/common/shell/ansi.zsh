# Colores de la shell en la sesión i3 con números ANSI (0-15), no RGB, así que
# siguen la paleta de kitty: color.ini (oscuro) o color-light.ini (claro). Para
# cambiar el tema de la terminal basta con cambiar esos dos archivos. Lo carga mono.zsh.
#   1 errores, comandos que no existen · 2 ok, comandos, ejecutables, rama limpia
#   3 avisos, cambios, comillas · 13 expansiones y redirecciones · 14 opciones
#   7 texto · 8 apagado · 12 carpetas, iconos del prompt · 15 ruta
export LS_COLORS='rs=0:fi=0:di=38;5;12:ln=38;5;14:or=38;5;1:mi=38;5;1:ex=38;5;2:pi=38;5;13:so=38;5;13:bd=38;5;3:cd=38;5;3:su=38;5;1:sg=38;5;3:tw=38;5;12:ow=38;5;12:st=38;5;12:mh=38;5;7:*.zip=38;5;3:*.tar=38;5;3:*.gz=38;5;3:*.7z=38;5;3:*.rar=38;5;3:*.xz=38;5;3:*.zst=38;5;3'
# ---- zsh-syntax-highlighting
# main: la línea de comando; brackets: paréntesis y llaves por nivel;
# regexp: targets y datos de pentesting; pattern: comandos peligrosos en rojo.
ZSH_HIGHLIGHT_HIGHLIGHTERS=(main brackets regexp pattern)
setopt interactive_comments  # para que `# algo` en la línea cuente como comentario
# Comandos: verde si existen, rojo si no (se nota antes de dar Enter).
ZSH_HIGHLIGHT_STYLES[default]='none'
ZSH_HIGHLIGHT_STYLES[unknown-token]='fg=1,bold'
ZSH_HIGHLIGHT_STYLES[command]='fg=2'
ZSH_HIGHLIGHT_STYLES[hashed-command]='fg=2'
ZSH_HIGHLIGHT_STYLES[alias]='fg=2'
ZSH_HIGHLIGHT_STYLES[suffix-alias]='fg=2,underline'
ZSH_HIGHLIGHT_STYLES[global-alias]='fg=14'
ZSH_HIGHLIGHT_STYLES[function]='fg=2'
ZSH_HIGHLIGHT_STYLES[builtin]='fg=2'
ZSH_HIGHLIGHT_STYLES[arg0]='fg=2'
ZSH_HIGHLIGHT_STYLES[precommand]='fg=2,italic'     # sudo, exec, noglob, proxychains...
ZSH_HIGHLIGHT_STYLES[reserved-word]='fg=13'        # if, for, while, do, done
ZSH_HIGHLIGHT_STYLES[commandseparator]='fg=8'      # ; && || |
ZSH_HIGHLIGHT_STYLES[autodirectory]='fg=15,underline'
# Argumentos
ZSH_HIGHLIGHT_STYLES[single-hyphen-option]='fg=14'  # -l -p
ZSH_HIGHLIGHT_STYLES[double-hyphen-option]='fg=14'  # --help
ZSH_HIGHLIGHT_STYLES[path]='fg=15,underline'
ZSH_HIGHLIGHT_STYLES[path_prefix]='fg=15'
ZSH_HIGHLIGHT_STYLES[path_pathseparator]='fg=8,underline'
ZSH_HIGHLIGHT_STYLES[path_prefix_pathseparator]='fg=8'
ZSH_HIGHLIGHT_STYLES[globbing]='fg=3,bold'          # * ? [..]
ZSH_HIGHLIGHT_STYLES[history-expansion]='fg=13,bold'  # !! !$
ZSH_HIGHLIGHT_STYLES[assign]='fg=12'                # VAR=valor
ZSH_HIGHLIGHT_STYLES[redirection]='fg=13'           # > >> < 2>&1
ZSH_HIGHLIGHT_STYLES[named-fd]='fg=13'
ZSH_HIGHLIGHT_STYLES[numeric-fd]='fg=13'
ZSH_HIGHLIGHT_STYLES[comment]='fg=8,italic'
# Comillas: el texto en amarillo, lo que se expande adentro en otro tono.
ZSH_HIGHLIGHT_STYLES[single-quoted-argument]='fg=3'
ZSH_HIGHLIGHT_STYLES[double-quoted-argument]='fg=3'
ZSH_HIGHLIGHT_STYLES[dollar-quoted-argument]='fg=3'
ZSH_HIGHLIGHT_STYLES[single-quoted-argument-unclosed]='fg=1'
ZSH_HIGHLIGHT_STYLES[double-quoted-argument-unclosed]='fg=1'
ZSH_HIGHLIGHT_STYLES[dollar-quoted-argument-unclosed]='fg=1'
ZSH_HIGHLIGHT_STYLES[dollar-double-quoted-argument]='fg=13'  # $VAR dentro de ""
ZSH_HIGHLIGHT_STYLES[back-double-quoted-argument]='fg=13'    # \" dentro de ""
ZSH_HIGHLIGHT_STYLES[back-dollar-quoted-argument]='fg=13'
ZSH_HIGHLIGHT_STYLES[rc-quote]='fg=13'
ZSH_HIGHLIGHT_STYLES[back-quoted-argument]='fg=13'
ZSH_HIGHLIGHT_STYLES[back-quoted-argument-delimiter]='fg=8'
ZSH_HIGHLIGHT_STYLES[command-substitution-delimiter]='fg=8'      # $( )
ZSH_HIGHLIGHT_STYLES[process-substitution-delimiter]='fg=8'      # <( )
ZSH_HIGHLIGHT_STYLES[arithmetic-expansion]='fg=13'               # $(( ))
# brackets: cada nivel de () [] {} con su color, y en rojo si no cierra.
ZSH_HIGHLIGHT_STYLES[bracket-level-1]='fg=12,bold'
ZSH_HIGHLIGHT_STYLES[bracket-level-2]='fg=13,bold'
ZSH_HIGHLIGHT_STYLES[bracket-level-3]='fg=14,bold'
ZSH_HIGHLIGHT_STYLES[bracket-level-4]='fg=3,bold'
ZSH_HIGHLIGHT_STYLES[bracket-error]='fg=1,bold'
ZSH_HIGHLIGHT_STYLES[cursor-matchingbracket]='standout'
# regexp: lo que importa en un comando de pentesting. Regex ERE de zsh (sin \b).
#   targets (IP, CIDR, IP:puerto, dominios .htb/.local/...) amarillo brillante
#   URLs verde brillante subrayado · usuario@ en blanco · hashes NTLM en rosa
#   $VARIABLES en negritas
typeset -gA ZSH_HIGHLIGHT_REGEXP
ZSH_HIGHLIGHT_REGEXP=(
  '[0-9]{1,3}(\.[0-9]{1,3}){3}(/[0-9]{1,2})?(:[0-9]{1,5})?'  'fg=11,bold'
  '[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.(htb|thm|vl|local|lan|corp|internal|com|net|org|io|mx)'  'fg=11,bold'
  '(https?|ftp|smb|ldaps?|ssh|tcp|wss?)://[^ ]+'  'fg=10,underline'
  '[A-Za-z0-9._-]+@'  'fg=15,bold'
  '[0-9a-fA-F]{32}(:[0-9a-fA-F]{32})?'  'fg=9'
  '\$\{?[A-Za-z_][A-Za-z0-9_]*\}?'  'fg=15,bold'
)
# pattern: lo que puede borrar o romper algo sin preguntar.
typeset -gA ZSH_HIGHLIGHT_PATTERNS
ZSH_HIGHLIGHT_PATTERNS=(
  'rm -rf *'   'fg=1,bold,underline'
  'rm -fr *'   'fg=1,bold,underline'
  'dd *of=*'   'fg=1,bold,underline'
  'mkfs*'      'fg=1,bold,underline'
  '--force'    'fg=1,bold'
)
# Sugerencias de zsh-autosuggestions: gris apagado, como un comentario.
ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=8'
# ---- Powerlevel10k
typeset -g POWERLEVEL9K_RULER_FOREGROUND=8
typeset -g POWERLEVEL9K_MULTILINE_FIRST_PROMPT_GAP_FOREGROUND=8
typeset -g POWERLEVEL9K_OS_ICON_FOREGROUND=12
typeset -g POWERLEVEL9K_PROMPT_CHAR_OK_{VIINS,VICMD,VIVIS,VIOWR}_FOREGROUND=2
typeset -g POWERLEVEL9K_PROMPT_CHAR_ERROR_{VIINS,VICMD,VIVIS,VIOWR}_FOREGROUND=1
typeset -g POWERLEVEL9K_DIR_FOREGROUND=15
typeset -g POWERLEVEL9K_DIR_SHORTENED_FOREGROUND=8
typeset -g POWERLEVEL9K_DIR_ANCHOR_FOREGROUND=15
typeset -g POWERLEVEL9K_VCS_VISUAL_IDENTIFIER_COLOR=2
typeset -g POWERLEVEL9K_VCS_LOADING_VISUAL_IDENTIFIER_COLOR=8
typeset -g POWERLEVEL9K_VCS_CLEAN_FOREGROUND=2
typeset -g POWERLEVEL9K_VCS_UNTRACKED_FOREGROUND=13
typeset -g POWERLEVEL9K_VCS_MODIFIED_FOREGROUND=3
typeset -g POWERLEVEL9K_STATUS_OK_FOREGROUND=2
typeset -g POWERLEVEL9K_STATUS_OK_PIPE_FOREGROUND=2
typeset -g POWERLEVEL9K_STATUS_ERROR_FOREGROUND=1
typeset -g POWERLEVEL9K_STATUS_ERROR_SIGNAL_FOREGROUND=1
typeset -g POWERLEVEL9K_STATUS_ERROR_PIPE_FOREGROUND=1
typeset -g POWERLEVEL9K_COMMAND_EXECUTION_TIME_FOREGROUND=12
typeset -g POWERLEVEL9K_BACKGROUND_JOBS_FOREGROUND=12
typeset -g POWERLEVEL9K_DIRENV_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_RUBY_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_PYTHON_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_GOLANG_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_NODEJS_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_RUST_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_DOTNET_CORE_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_FLUTTER_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_LUA_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_JAVA_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_PERL_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_ERLANG_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_ELIXIR_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_POSTGRES_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_PHP_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_HASKELL_FOREGROUND=12
typeset -g POWERLEVEL9K_ASDF_JULIA_FOREGROUND=12
typeset -g POWERLEVEL9K_NORDVPN_FOREGROUND=12
typeset -g POWERLEVEL9K_RANGER_FOREGROUND=12
typeset -g POWERLEVEL9K_YAZI_FOREGROUND=12
typeset -g POWERLEVEL9K_NNN_FOREGROUND=12
typeset -g POWERLEVEL9K_LF_FOREGROUND=12
typeset -g POWERLEVEL9K_XPLR_FOREGROUND=12
typeset -g POWERLEVEL9K_VIM_SHELL_FOREGROUND=12
typeset -g POWERLEVEL9K_MIDNIGHT_COMMANDER_FOREGROUND=12
typeset -g POWERLEVEL9K_NIX_SHELL_FOREGROUND=12
typeset -g POWERLEVEL9K_CHEZMOI_SHELL_FOREGROUND=12
typeset -g POWERLEVEL9K_DISK_USAGE_NORMAL_FOREGROUND=12
typeset -g POWERLEVEL9K_DISK_USAGE_WARNING_FOREGROUND=3
typeset -g POWERLEVEL9K_DISK_USAGE_CRITICAL_FOREGROUND=1
typeset -g POWERLEVEL9K_RAM_FOREGROUND=12
typeset -g POWERLEVEL9K_SWAP_FOREGROUND=12
typeset -g POWERLEVEL9K_LOAD_NORMAL_FOREGROUND=12
typeset -g POWERLEVEL9K_LOAD_WARNING_FOREGROUND=3
typeset -g POWERLEVEL9K_LOAD_CRITICAL_FOREGROUND=1
typeset -g POWERLEVEL9K_TODO_FOREGROUND=12
typeset -g POWERLEVEL9K_TIMEWARRIOR_FOREGROUND=12
typeset -g POWERLEVEL9K_TASKWARRIOR_FOREGROUND=12
typeset -g POWERLEVEL9K_PER_DIRECTORY_HISTORY_LOCAL_FOREGROUND=12
typeset -g POWERLEVEL9K_PER_DIRECTORY_HISTORY_GLOBAL_FOREGROUND=12
typeset -g POWERLEVEL9K_CPU_ARCH_FOREGROUND=12
typeset -g POWERLEVEL9K_CONTEXT_ROOT_FOREGROUND=1
typeset -g POWERLEVEL9K_CONTEXT_{REMOTE,REMOTE_SUDO}_FOREGROUND=12
typeset -g POWERLEVEL9K_CONTEXT_FOREGROUND=12
typeset -g POWERLEVEL9K_VIRTUALENV_FOREGROUND=12
typeset -g POWERLEVEL9K_ANACONDA_FOREGROUND=12
typeset -g POWERLEVEL9K_PYENV_FOREGROUND=12
typeset -g POWERLEVEL9K_GOENV_FOREGROUND=12
typeset -g POWERLEVEL9K_NODENV_FOREGROUND=12
typeset -g POWERLEVEL9K_NVM_FOREGROUND=12
typeset -g POWERLEVEL9K_NODEENV_FOREGROUND=12
typeset -g POWERLEVEL9K_NODE_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_GO_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_RUST_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_DOTNET_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_PHP_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_LARAVEL_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_JAVA_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_PACKAGE_FOREGROUND=12
typeset -g POWERLEVEL9K_RBENV_FOREGROUND=12
typeset -g POWERLEVEL9K_RVM_FOREGROUND=12
typeset -g POWERLEVEL9K_FVM_FOREGROUND=12
typeset -g POWERLEVEL9K_LUAENV_FOREGROUND=12
typeset -g POWERLEVEL9K_JENV_FOREGROUND=12
typeset -g POWERLEVEL9K_PLENV_FOREGROUND=12
typeset -g POWERLEVEL9K_PERLBREW_FOREGROUND=12
typeset -g POWERLEVEL9K_PHPENV_FOREGROUND=12
typeset -g POWERLEVEL9K_SCALAENV_FOREGROUND=12
typeset -g POWERLEVEL9K_HASKELL_STACK_FOREGROUND=12
typeset -g POWERLEVEL9K_KUBECONTEXT_DEFAULT_FOREGROUND=12
typeset -g POWERLEVEL9K_TERRAFORM_OTHER_FOREGROUND=12
typeset -g POWERLEVEL9K_TERRAFORM_VERSION_FOREGROUND=12
typeset -g POWERLEVEL9K_AWS_DEFAULT_FOREGROUND=12
typeset -g POWERLEVEL9K_AWS_EB_ENV_FOREGROUND=12
typeset -g POWERLEVEL9K_AZURE_OTHER_FOREGROUND=12
typeset -g POWERLEVEL9K_GCLOUD_FOREGROUND=12
typeset -g POWERLEVEL9K_GOOGLE_APP_CRED_DEFAULT_FOREGROUND=12
typeset -g POWERLEVEL9K_TOOLBOX_FOREGROUND=12
typeset -g POWERLEVEL9K_PUBLIC_IP_FOREGROUND=12
typeset -g POWERLEVEL9K_VPN_IP_FOREGROUND=12
typeset -g POWERLEVEL9K_IP_FOREGROUND=12
typeset -g POWERLEVEL9K_PROXY_FOREGROUND=12
typeset -g POWERLEVEL9K_BATTERY_LOW_FOREGROUND=1
typeset -g POWERLEVEL9K_BATTERY_{CHARGING,CHARGED}_FOREGROUND=12
typeset -g POWERLEVEL9K_BATTERY_DISCONNECTED_FOREGROUND=3
typeset -g POWERLEVEL9K_WIFI_FOREGROUND=12
typeset -g POWERLEVEL9K_TIME_FOREGROUND=12
if [[ -n $_mono_gitfmt ]]; then
  local _f=$_mono_gitfmt
  _f=${_f//'#4fb3f9'/'14'}
  _f=${_f//'#60a5fa'/'2'}
  _f=${_f//'#8792a8'/'8'}
  _f=${_f//'#93c5fd'/'13'}
  _f=${_f//'#a3c4f3'/'3'}
  _f=${_f//'#dbeafe'/'1'}
  functions[my_git_formatter]=$_f
fi
