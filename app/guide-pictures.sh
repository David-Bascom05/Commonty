#!/bin/sh
# Renews the guides' pictures from the real screens: the walk (--walk) on its
# made-up account, photographed at the steps below. Needs the app built
# (cargo build -p commonty-app), git-remote-commonty on PATH, Xvfb, a D-Bus
# session and ImageMagick.
#   app/guide-pictures.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
guide=$here/../docs/guide

# the walk's step: the picture it becomes
picture() {
  case $1 in
    Files) echo apps/files/list ;;
    FileMarkdown) echo apps/files/open ;;
    FilesUploads) echo apps/files/upload ;;
    FilesTrash) echo apps/files/trash ;;
    FilesBuckets) echo apps/files/buckets ;;
    GamesLibrary) echo apps/games/library ;;
    GamesRibbon) echo apps/games/start ;;
    GameServerPage) echo apps/games/server ;;
    Mail) echo apps/mail/inbox ;;
    MailRead) echo apps/mail/message ;;
    MailCompose) echo apps/mail/write ;;
    MailAddresses) echo apps/mail/addresses ;;
    Computers) echo apps/computers/list ;;
    ComputerNewPopup) echo apps/computers/new ;;
    ComputerRunning) echo apps/computers/one ;;
    ComputersSettings) echo apps/computers/settings ;;
    Movies) echo apps/movies/library ;;
    MoviesRibbon) echo apps/movies/title ;;
    MoviesImportPicked) echo apps/movies/add ;;
    OrgList) echo sharing/list ;;
    OrgAcme) echo sharing/organisation ;;
    SettingsHardware) echo your-boxes/boxes ;;
    AddBox) echo your-boxes/add ;;
    PasswordsPickBank) echo apps/passwords/item ;;
    PasswordsSettings) echo apps/passwords/settings ;;
    PagesOpen) echo apps/pages/page ;;
    PagesDatabase) echo apps/pages/database ;;
    PagesCommentAdd) echo apps/pages/comments ;;
    GitCreated) echo apps/git/empty ;;
    GitFolder) echo apps/git/code ;;
    GitPullOpened) echo apps/git/pull ;;
    PhotosFirstPaint) echo apps/photos/timeline ;;
    PhotoOpen) echo apps/photos/photo ;;
    PhotoEdit) echo apps/photos/edit ;;
    SharedOpen) echo apps/photos/shared ;;
    PhotoImport) echo apps/photos/import ;;
    PhotoTrashSettings) echo apps/photos/backup ;;
    GitCommit) echo apps/git/commit ;;
    GitBranches) echo apps/git/branches ;;
    GitPartDrawn) echo apps/git/part ;;
    GitPartOverlay) echo apps/git/part-changed ;;
    GitBoardDrawn) echo apps/git/board ;;
    GitSearchCode) echo apps/git/search ;;
    GitIssueLabel) echo apps/git/issue ;;
    ProjectsTeam) echo apps/projects/list ;;
    ProjectsRoadmap) echo apps/projects/roadmap ;;
    ProjectsGantt) echo apps/projects/gantt ;;
    ProjectsReports) echo apps/projects/reports ;;
    Music) echo apps/music/home ;;
    MusicSuggest) echo apps/music/search ;;
    MusicQueue) echo apps/music/queue ;;
    MusicNewList) echo apps/music/playlists ;;
    MusicRecordSave) echo apps/music/record ;;
    GameInvite) echo apps/games/invite ;;
    GameWorlds) echo apps/games/worlds ;;
    GameMods) echo apps/games/mods ;;
    GameConsole) echo apps/games/console ;;
    MailDrafts) echo apps/mail/drafts ;;
    PhotoDetails) echo apps/photos/details ;;
    PhotoMap) echo apps/photos/map ;;
    SharedPeople) echo apps/photos/people ;;
    PasswordsTyped) echo apps/passwords/edit ;;
    RecoveryShow) echo start-here/recovery-key ;;
    Home) echo start-here/home ;;
    SettingsDevice) echo start-here/this-device ;;
    SettingsAccount) echo settings/account ;;
    AddDevice) echo start-here/add-device ;;
    AddDeviceAsks) echo start-here/approve ;;
    Locked) echo start-here/locked ;;
  esac
}

# as the walk calls it after each step (WALK_SHOT)
if [ "${1:-}" = --shot ]; then
  p=$(picture "$2")
  [ -z "$p" ] && exit 0
  # painted, and any passing notice gone: one with Undo stays longer, an error 30 s
  case $2 in MailAddresses) sleep 12 ;; ComputersSettings) sleep 32 ;; *) sleep 3 ;; esac
  # a photo or a poster has more colours than a palette holds
  case $p in apps/photos/*|apps/movies/*) set -- PNG24 ;; *) set -- PNG8 +dither -colors 256 ;; esac
  to=$1; shift
  import -window root -crop 1280x800+0+0 +repage -resize 960x -strip "$@" "$to:$guide/$p.png"
  exit 0
fi

export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LIBGL_ALWAYS_SOFTWARE=1
status=0
WALK_SECTIONS=${GUIDE_SECTIONS:-photos,files,git,settings} WALK_UNTIL=${GUIDE_UNTIL:-Locked} WALK_SHOT="sh $here/guide-pictures.sh --shot" \
  xvfb-run -a -s "-screen 0 1280x900x24" dbus-run-session -- "${APP:-$here/../target/debug/commonty-app}" --walk || status=$?
# 2 is the walk stopped where it was told to
[ "$status" = 2 ]
