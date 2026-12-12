%global debug_package %{nil}
%global _build_id_links none
%global _buildhost reproducible
%global source_date_epoch_from_changelog 0
%global use_source_date_epoch_as_buildtime 1
%global clamp_mtime_to_source_date_epoch 1
%global build_mtime_policy clamp_to_source_date_epoch

Name:           sc3-rgb-plus
Version:        %{sc3_version}
Release:        2%{?dist}
Summary:        FIFINE SC3 RGB+ mixer controller
License:        MIT
URL:            https://github.com/4eloveek/fifine-sc3-rgb-plus-linux
Source0:        %{name}-%{version}.tar.gz
ExclusiveArch:  x86_64

BuildRequires:  gcc
BuildRequires:  cargo
BuildRequires:  desktop-file-utils
%if 0%{?sc3_suse}
BuildRequires:  python313-base
Requires:       python313-pyside6 >= 6.6
Requires:       glib2-tools
Requires:       udev
%else
BuildRequires:  python3
Requires:       python3-pyside6 >= 6.6
Requires:       glib2
Requires:       systemd-udev
%endif
Requires:       /usr/bin/curl
Requires:       ca-certificates

%description
Control mixer lighting and presets, assign Linux applications to CUSTOM A-D,
and manage SC3 firmware. Includes the Rust USB backend and Qt desktop app.

%prep
%autosetup

%build
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$PWD=."
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$PWD=. -Cdebuginfo=0"
CARGO_TARGET_DIR=target cargo build --locked --release --bin sc3-rgb-backend

%install
sh packaging/stage.sh "%{buildroot}" target/release/sc3-rgb-backend
install -D -m644 udev/70-fifine-sc3-rgb.rules "%{buildroot}/usr/lib/udev/rules.d/70-fifine-sc3-rgb.rules"
%if 0%{?sc3_suse}
# Tumbleweed packages PySide6 for Python 3.13, independently of /usr/bin/python3.
sed -i '1s@/usr/bin/python3 @/usr/bin/python3.13 @' "%{buildroot}/usr/lib/%{name}/launch"
%endif
%check
desktop-file-validate "%{buildroot}/usr/share/applications/%{name}.desktop"

%post
/usr/bin/udevadm control --reload-rules >/dev/null 2>&1 || :

%postun
/usr/bin/udevadm control --reload-rules >/dev/null 2>&1 || :

%files
%license LICENSE
%{_bindir}/%{name}
/usr/lib/%{name}/
%{_datadir}/applications/%{name}.desktop
%{_datadir}/pixmaps/%{name}.png
/usr/lib/udev/rules.d/70-fifine-sc3-rgb.rules
