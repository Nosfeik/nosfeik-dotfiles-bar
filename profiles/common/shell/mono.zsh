# Colores de la shell con la paleta de la barra (solo sesión i3).
# ~/.zshrc lo carga si XDG_SESSION_TYPE=x11. ansi.zsh usa números ANSI en lugar
# de RGB, así que el modo claro/oscuro y el tema los pone kitty con su paleta
# (color.ini o color-light.ini) y aquí no hay que cambiar nada por modo.

# ansi.zsh asigna ZSH_HIGHLIGHT_STYLES[...]: sin zsh-syntax-highlighting
# cargado todavía no sería un array asociativo y la asignación fallaría.
typeset -gA ZSH_HIGHLIGHT_STYLES
typeset -g _mono_dir=${${(%):-%x}:A:h}
# Original body of p10k's git formatter, patched once from this copy.
(( $+functions[my_git_formatter] )) && typeset -g _mono_gitfmt=${functions[my_git_formatter]}

_mono_apply() {
  source $_mono_dir/ansi.zsh
  (( $+functions[p10k] )) && p10k reload
}
_mono_apply
unfunction _mono_apply
