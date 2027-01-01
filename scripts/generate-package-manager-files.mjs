import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const [, , format, ...rawArgs] = process.argv;

/** @param {string[]} args */
function parseOptions(args) {
  /** @type {Record<string, string>} */
  const options = {};
  for (let index = 0; index < args.length; index += 2) {
    const flag = args[index];
    const value = args[index + 1];
    if (!flag?.startsWith('--') || value === undefined) {
      throw new Error(`Expected --name value pairs, received: ${args.join(' ')}`);
    }
    options[flag.slice(2)] = value;
  }
  return options;
}

const options = parseOptions(rawArgs);
for (const name of ['version', 'sha256', 'repository', 'asset', 'output']) {
  if (!options[name]) throw new Error(`Missing required option --${name}`);
}

if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(options.version)) {
  throw new Error(`Invalid release version: ${options.version}`);
}
if (!/^[0-9a-f]{64}$/i.test(options.sha256)) {
  throw new Error('SHA-256 must contain exactly 64 hexadecimal characters');
}
if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(options.repository)) {
  throw new Error(`Invalid GitHub repository: ${options.repository}`);
}
if (!/^[A-Za-z0-9_.+-]+$/.test(options.asset)) {
  throw new Error(`Invalid release asset name: ${options.asset}`);
}

const assetUrl = `https://github.com/${options.repository}/releases/download/v${options.version}/${options.asset}`;

/**
 * The macOS part of the cask: one dmg for each architecture when `--intel-asset` is given,
 * otherwise the single universal dmg of older releases.
 */
function macosStanzas() {
  const intelAsset = options['intel-asset'];
  const intelChecksum = options['intel-sha256'];
  if (intelAsset === undefined && intelChecksum === undefined) {
    return {
      arch: '',
      asset: options.asset,
      checksum: `    sha256 "${options.sha256.toLowerCase()}"`,
    };
  }
  if (!/^[0-9a-f]{64}$/i.test(intelChecksum ?? '')) {
    throw new Error('Intel SHA-256 must contain exactly 64 hexadecimal characters');
  }
  if (
    !options.asset.endsWith('_aarch64.dmg') ||
    intelAsset !== options.asset.replace(/_aarch64\.dmg$/, '_x64.dmg')
  ) {
    throw new Error(`Unmatched macOS release assets: ${options.asset}, ${intelAsset}`);
  }
  return {
    arch: '  arch arm: "aarch64", intel: "x64"\n',
    asset: options.asset.replace(/_aarch64\.dmg$/, '_#{arch}.dmg'),
    checksum: `    sha256 arm:   "${options.sha256.toLowerCase()}",
           intel: "${intelChecksum.toLowerCase()}"`,
  };
}

function generateHomebrew() {
  for (const name of ['linux-sha256', 'linux-asset']) {
    if (!options[name]) throw new Error(`Missing required option --${name}`);
  }
  if (!/^[0-9a-f]{64}$/i.test(options['linux-sha256'])) {
    throw new Error('Linux SHA-256 must contain exactly 64 hexadecimal characters');
  }
  if (!/^[A-Za-z0-9_.+-]+$/.test(options['linux-asset'])) {
    throw new Error(`Invalid Linux release asset name: ${options['linux-asset']}`);
  }
  const macos = macosStanzas();
  const releaseUrl = `https://github.com/${options.repository}/releases/download/v${options.version}`;
  const cask = `cask "procyon" do
${macos.arch}  os macos: "${macos.asset}", linux: "${options['linux-asset']}"

  version "${options.version}"

  on_macos do
${macos.checksum}

    app "Procyon.app"
    binary "#{appdir}/Procyon.app/Contents/Resources/procyon", target: "procyon"
  end
  on_linux do
    sha256 "${options['linux-sha256'].toLowerCase()}"

    depends_on arch: :x86_64

    app_image "${options['linux-asset']}", target: "Procyon.AppImage"
  end

  url "${releaseUrl}/#{os}"
  name "Procyon"
  desc "Keyboard-first dual-pane file manager for local, remote and cloud storage"
  homepage "https://github.com/${options.repository}"

  # brew uninstall --zap also removes settings, workspaces and the semantic index.
  zap trash: [
    "~/.config/procyon",
    "~/.local/share/procyon",
    "~/.cache/procyon",
    "~/Library/Application Support/procyon",
    "~/Library/Application Support/nl.erikvullings.procyon",
    "~/Library/Caches/procyon",
    "~/Library/Caches/nl.erikvullings.procyon",
    "~/Library/HTTPStorages/nl.erikvullings.procyon",
    "~/Library/Preferences/nl.erikvullings.procyon.plist",
    "~/Library/Saved Application State/nl.erikvullings.procyon.savedState",
    "~/Library/WebKit/nl.erikvullings.procyon",
  ]
end
`;
  mkdirSync(dirname(options.output), { recursive: true });
  writeFileSync(options.output, cask, 'utf8');
}

function generateChocolatey() {
  // Chocolatey rejects the hyphenated pre-release suffix our other release artifacts use
  // (e.g. "0.1.0-6") - it wants dotted numeric identifiers instead ("0.1.0.6").
  const chocolateyVersion = options.version.replace('-', '.');
  const nuspec = `<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://schemas.microsoft.com/packaging/2011/08/nuspec.xsd">
  <metadata>
    <id>procyon</id>
    <version>${chocolateyVersion}</version>

    <title>Procyon</title>
    <authors>Erik Vullings</authors>
    <owners>Erik Vullings</owners>
    <copyright>Copyright (c) 2026 Erik Vullings</copyright>

    <requireLicenseAcceptance>false</requireLicenseAcceptance>

    <projectUrl>https://erikvullings.github.io/procyon/</projectUrl>
    <packageSourceUrl>https://github.com/${options.repository}</packageSourceUrl>
    <projectSourceUrl>https://github.com/${options.repository}</projectSourceUrl>
    <docsUrl>https://github.com/${options.repository}#readme</docsUrl>
    <bugTrackerUrl>https://github.com/${options.repository}/issues</bugTrackerUrl>

    <licenseUrl>https://github.com/${options.repository}/blob/main/LICENSE</licenseUrl>

    <iconUrl>https://cdn.jsdelivr.net/gh/${options.repository}@v${options.version}/apps/fm-desktop/src-tauri/icons/icon.png</iconUrl>

    <summary>Keyboard-first dual-pane file manager for local, remote and cloud storage, with optional AI assistance.</summary>

    <description>Procyon is a keyboard-first dual-pane file manager for Windows, macOS and Linux. Browse local folders, SFTP and FTP/FTPS servers, WebDAV, S3-compatible storage, OneDrive and archives as one file system, with a browser mode for managing files on a server or NAS.

Copy, move, sync and compare with cancellable, resumable jobs and explicit conflict handling. Tabs, workspaces, a collection basket, multi-rename, an embedded terminal with SSH shells, a document viewer and editor, and disk usage treemaps are built in.

AI is optional and under your control: semantic search and cited answers over folders you approve, chat in any pane, document summaries and image generation. Use local models or your own cloud endpoints; each cloud endpoint needs your consent first.

Plugins run in a restricted Lua sandbox. Procyon is open source under the MIT License.</description>

    <tags>
      file-manager dual-pane explorer total-commander commander sftp ftp webdav s3 archive ai windows macos linux productivity
    </tags>

    <releaseNotes>
      https://github.com/${options.repository}/releases/tag/v${options.version}
    </releaseNotes>
  </metadata>
</package>
`;
  const install = `$ErrorActionPreference = 'Stop'

$packageArgs = @{
  packageName    = 'procyon'
  fileType       = 'exe'
  url64bit       = '${assetUrl}'
  checksum64     = '${options.sha256.toLowerCase()}'
  checksumType64 = 'sha256'
  silentArgs     = '/S'
  validExitCodes = @(0)
  softwareName   = 'Procyon*'
}

Install-ChocolateyPackage @packageArgs

# Puts the \`procyon\` command on PATH.
$installed = Get-UninstallRegistryKey -SoftwareName 'Procyon*' | Select-Object -First 1
if ($installed.InstallLocation) {
  $executable = Join-Path $installed.InstallLocation.Trim('"') 'Procyon.exe'
  if (Test-Path $executable) { Install-BinFile -Name 'procyon' -Path $executable -UseStart }
}
`;
  const toolsDir = join(options.output, 'tools');
  mkdirSync(toolsDir, { recursive: true });
  writeFileSync(join(options.output, 'procyon.nuspec'), nuspec, 'utf8');
  writeFileSync(join(toolsDir, 'chocolateyinstall.ps1'), install, 'utf8');
  writeFileSync(
    join(toolsDir, 'chocolateyuninstall.ps1'),
    "Uninstall-BinFile -Name 'procyon'\n",
    'utf8',
  );
}

if (format === 'homebrew') generateHomebrew();
else if (format === 'chocolatey') generateChocolatey();
else throw new Error(`Expected package format "homebrew" or "chocolatey", received: ${format}`);
