# Pick or create something in the navgator app and go there. Needs the running
# app.
#
#   source navgator.zsh
#   bindkey '^T' navigate
#   bindkey '^N' navgator-create
_navgator_go() {
  local dir
  # What is on the line becomes the search, or the name of the new thing.
  dir="$(navgator "$1" "$BUFFER" </dev/null)" || { zle reset-prompt; return 0 }
  if [[ -d "$dir" ]]; then
    BUFFER="cd -- ${(q)dir}"
    zle accept-line
  else
    zle reset-prompt
  fi
}
navigate() { _navgator_go pick }
navgator-create() { _navgator_go create }
zle -N navigate
zle -N navgator-create
