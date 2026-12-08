# GitHub's Packer template for ubuntu-24.04 (runner-images,
# images/ubuntu/templates/build.ubuntu-24_04.pkr.hcl), provisioner by
# provisioner, cut into stages: each stage is one boot of the VM and one
# layer of the image (a qcow2 over the one before), so a change late in the
# list rebuilds only the stages from there. Sourced by run.sh.
IF=/imagegeneration
HS=$IF/helpers
IS=$IF/installers
IMAGE_VERSION=$(cat $P/image-version)
APT_SNAPSHOT=$(cat $P/apt-snapshot)

case $stage in
1)
  inline "$ROOT" "" "mkdir $IF" "chmod 777 $IF"
  upload $SRC/scripts/helpers $HS
  script "$ROOT" "" configure-apt-mock.sh
  script "$ROOT" "HELPER_SCRIPTS=$HS DEBIAN_FRONTEND=noninteractive APT_SNAPSHOT_TIMESTAMP=$APT_SNAPSHOT" \
    install-ms-repos.sh configure-apt-sources.sh configure-apt.sh
  script "$ROOT" "" configure-limits.sh
  upload $SRC/scripts/build $IS
  upload $SRC/assets/post-gen $IF
  upload $SRC/scripts/tests $IF
  upload $SRC/scripts/docs-gen $IF
  upload $P/runner-images/helpers/software-report-base $IF/docs-gen/
  upload $SRC/toolsets/toolset-2404.json $IS/toolset.json
  inline "$ROOT" "" "mv $IF/docs-gen $IF/SoftwareReport" "mv $IF/post-gen $IF/post-generation"
  script "$ROOT" "HELPER_SCRIPTS=$HS IMAGE_VERSION=$IMAGE_VERSION IMAGEDATA_FILE=$IF/imagedata.json" configure-image-data.sh
  script "$ROOT" "IMAGE_VERSION=$IMAGE_VERSION IMAGE_OS=ubuntu24 HELPER_SCRIPTS=$HS" configure-environment.sh
  script "$ROOT" "DEBIAN_FRONTEND=noninteractive HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS" install-apt-vital.sh
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS" install-powershell.sh
  script "$PWSH" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS" Install-PowerShellModules.ps1 Install-PowerShellAzModules.ps1
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS DEBIAN_FRONTEND=noninteractive" \
    install-actions-cache.sh install-apt-common.sh install-azcopy.sh install-azure-cli.sh \
    install-azure-devops-cli.sh install-bicep.sh install-apache.sh install-aws-tools.sh
  ;;
2)
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS DEBIAN_FRONTEND=noninteractive" \
    install-clang.sh install-swift.sh install-cmake.sh install-codeql-bundle.sh install-awf.sh \
    install-container-tools.sh install-dotnetcore-sdk.sh install-microsoft-edge.sh \
    install-gcc-compilers.sh install-firefox.sh install-gfortran.sh install-git.sh \
    install-git-lfs.sh install-github-cli.sh install-google-chrome.sh install-google-cloud-cli.sh
  ;;
3)
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS DEBIAN_FRONTEND=noninteractive" \
    install-haskell.sh install-java-tools.sh install-kubernetes-tools.sh install-miniconda.sh \
    install-kotlin.sh install-mysql.sh install-nginx.sh install-nvm.sh install-nodejs.sh \
    install-copilot-cli.sh install-bazel.sh install-php.sh install-postgresql.sh install-pulumi.sh \
    install-ruby.sh install-rust.sh install-julia.sh install-selenium.sh install-packer.sh \
    install-vcpkg.sh configure-dpkg.sh install-yq.sh
  ;;
4)
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS DEBIAN_FRONTEND=noninteractive" \
    install-android-sdk.sh install-pypy.sh install-python.sh install-zstd.sh install-ninja.sh
  ;;
5)
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS" install-docker.sh
  script "$PWSH" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS" Install-Toolset.ps1 Configure-Toolset.ps1
  script "$ROOT" "HELPER_SCRIPTS=$HS INSTALLER_SCRIPT_FOLDER=$IS" install-pipx-packages.sh
  script "$USER_SH" "HELPER_SCRIPTS=$HS DEBIAN_FRONTEND=noninteractive INSTALLER_SCRIPT_FOLDER=$IS" install-homebrew.sh
  script "$ROOT" "HELPER_SCRIPTS=$HS" configure-snap.sh
  script "$ROOT" "" list-dpkg.sh
  # "Reboot VM": the end of this stage is the reboot
  ;;
6)
  script "$ROOT" "" cleanup.sh
  inline "/bin/sh -c '{{ .Vars }} {{ .Path }}'" "IMAGE_VERSION=$IMAGE_VERSION INSTALLER_SCRIPT_FOLDER=$IS" \
    "pwsh -File $IF/SoftwareReport/Generate-SoftwareReport.ps1 -OutputDirectory $IF" \
    "pwsh -File $IF/tests/RunAll-Tests.ps1 -OutputDirectory $IF"
  results $IF/software-report.md $IF/software-report.json
  script "$ROOT" "HELPER_SCRIPT_FOLDER=$HS INSTALLER_SCRIPT_FOLDER=$IS IMAGE_FOLDER=$IF" configure-system.sh
  script "$ROOT" "HELPER_SCRIPTS=$HS" post-build-validation.sh
  inline "$ROOT" "" "sleep 30" "export HISTSIZE=0 && sync"
  ;;
esac
