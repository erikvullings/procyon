import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { inflateSync } from 'node:zlib';
import { load } from 'js-yaml';

import { installNativeRuntimeAlias } from './build-semantic-developer-bundle.mjs';
import { generateUpdaterManifest } from './generate-updater-manifest.mjs';

const repoRoot = dirname(dirname(fileURLToPath(import.meta.url)));

test('native web links allow only HTTP and HTTPS in the system browser', () => {
  const capability = JSON.parse(
    read('apps', 'fm-desktop', 'src-tauri', 'capabilities', 'default.json'),
  );
  const opener = capability.permissions.find(
    (permission) => permission.identifier === 'opener:allow-open-url',
  );
  assert.deepEqual(opener?.allow, [{ url: 'https://*' }, { url: 'http://*' }]);
  assert.ok(!capability.permissions.includes('opener:default'));
});

function read(...segments) {
  return readFileSync(join(repoRoot, ...segments), 'utf8');
}

function workflow(name) {
  return load(read('.github', 'workflows', name));
}

function workflowText(name) {
  return read('.github', 'workflows', name);
}

function pngAlphaBounds(path) {
  const png = readFileSync(path);
  assert.equal(png.subarray(0, 8).toString('hex'), '89504e470d0a1a0a');
  let offset = 8;
  let width;
  let height;
  const compressed = [];
  while (offset < png.length) {
    const length = png.readUInt32BE(offset);
    const type = png.subarray(offset + 4, offset + 8).toString('ascii');
    const data = png.subarray(offset + 8, offset + 8 + length);
    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      assert.equal(data[8], 8, 'icon source must use 8-bit channels');
      assert.equal(data[9], 6, 'icon source must be RGBA');
    } else if (type === 'IDAT') {
      compressed.push(data);
    }
    offset += length + 12;
  }
  assert.ok(width && height);
  const bytesPerPixel = 4;
  const rowBytes = width * bytesPerPixel;
  const filtered = inflateSync(Buffer.concat(compressed));
  const pixels = Buffer.alloc(rowBytes * height);
  const paeth = (left, above, upperLeft) => {
    const estimate = left + above - upperLeft;
    const leftDistance = Math.abs(estimate - left);
    const aboveDistance = Math.abs(estimate - above);
    const upperLeftDistance = Math.abs(estimate - upperLeft);
    if (leftDistance <= aboveDistance && leftDistance <= upperLeftDistance) return left;
    return aboveDistance <= upperLeftDistance ? above : upperLeft;
  };
  for (let y = 0; y < height; y += 1) {
    const filter = filtered[y * (rowBytes + 1)];
    for (let x = 0; x < rowBytes; x += 1) {
      const raw = filtered[y * (rowBytes + 1) + x + 1];
      const index = y * rowBytes + x;
      const left = x < bytesPerPixel ? 0 : pixels[index - bytesPerPixel];
      const above = y === 0 ? 0 : pixels[index - rowBytes];
      const upperLeft = y === 0 || x < bytesPerPixel ? 0 : pixels[index - rowBytes - bytesPerPixel];
      pixels[index] =
        filter === 0
          ? raw
          : filter === 1
            ? (raw + left) & 0xff
            : filter === 2
              ? (raw + above) & 0xff
              : filter === 3
                ? (raw + Math.floor((left + above) / 2)) & 0xff
                : (raw + paeth(left, above, upperLeft)) & 0xff;
    }
  }
  let minX = width;
  let minY = height;
  let maxX = -1;
  let maxY = -1;
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      if (pixels[y * rowBytes + x * bytesPerPixel + 3] === 0) continue;
      minX = Math.min(minX, x);
      minY = Math.min(minY, y);
      maxX = Math.max(maxX, x);
      maxY = Math.max(maxY, y);
    }
  }
  return { width, height, minX, minY, maxX: maxX + 1, maxY: maxY + 1 };
}

/// Scratch space inside the repository, never a shared temporary directory.
function scratchDirectory(prefix) {
  const parent = join(repoRoot, 'target', 'desktop-packaging-tests');
  mkdirSync(parent, { recursive: true });
  const directory = join(parent, `${prefix}${process.pid}`);
  rmSync(directory, { force: true, recursive: true });
  mkdirSync(directory, { recursive: true });
  return directory;
}

test('desktop Cargo metadata and Tauri bootstrap config agree on product identity and icons', () => {
  const workspaceCargo = read('Cargo.toml');
  const cargo = read('apps', 'fm-desktop', 'src-tauri', 'Cargo.toml');
  const config = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  const workspaceVersion = workspaceCargo.match(/^version = "([^"]+)"$/m)?.[1];

  assert.match(cargo, /version\.workspace = true/);
  assert.match(cargo, /\[package\.metadata\.desktop\]/);
  assert.match(cargo, /product-name = "Procyon"/);
  assert.match(cargo, /identifier = "nl\.erikvullings\.procyon"/);
  assert.match(cargo, /icons = \[/);
  assert.equal(config.productName, 'Procyon');
  assert.equal(config.mainBinaryName, 'Procyon');
  assert.equal(config.identifier, 'nl.erikvullings.procyon');

  const derived = JSON.parse(
    execFileSync('node', ['scripts/build-tauri.mjs', '--print-config'], {
      cwd: repoRoot,
      encoding: 'utf8',
    }),
  );
  assert.equal(derived.productName, config.productName);
  assert.equal(derived.version, workspaceVersion);
  assert.equal(derived.identifier, config.identifier);
  assert.deepEqual(derived.bundle.icon, config.bundle.icon);
  assert.equal(derived.bundle.createUpdaterArtifacts, false);
});

test('the root Tauri build command uses the metadata-derived build wrapper', () => {
  const rootPackage = JSON.parse(read('package.json'));
  assert.equal(rootPackage.scripts['build:tauri'], 'node scripts/build-tauri.mjs');
});

test('desktop packaging rebuilds the SVGO resource from its independent lockfile', () => {
  const config = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  const ci = workflow('ci.yml');
  const release = workflow('release-desktop.yml');
  assert.equal(config.bundle.resources['../../../plugins'], 'plugins');
  assert.match(
    config.build.beforeBuildCommand,
    /^node \.\.\/\.\.\/scripts\/build-svgo-plugin\.mjs && pnpm exec cross-env VITE_RUNTIME=tauri /,
  );
  assert.equal(
    statSync(
      join(repoRoot, 'apps', 'fm-desktop', '..', '..', 'scripts', 'build-svgo-plugin.mjs'),
    ).isFile(),
    true,
  );
  assert.match(read('scripts', 'build-svgo-plugin.mjs'), /--frozen-lockfile/);
  assert.match(read('scripts', 'build-svgo-plugin.mjs'), /build:procyon/);
  const nativeSteps = ci.jobs['native-spa-smoke'].steps;
  const prepare = nativeSteps.findIndex(
    (step) => step.run === 'node scripts/build-svgo-plugin.mjs',
  );
  const compile = nativeSteps.findIndex((step) => /cargo build -p fm-desktop/.test(step.run ?? ''));
  assert.ok(
    prepare >= 0 && compile > prepare,
    'the direct cargo build must prepare the plugin first',
  );
  assert.match(workflowText('ci.yml'), /'scripts\/build-svgo-plugin\.mjs'/);
  for (const job of [
    ci.jobs.desktop,
    release.jobs.macos,
    release.jobs.linux,
    release.jobs.windows,
  ]) {
    assert.ok(job.steps.some((step) => /build:tauri/.test(step.run ?? '')));
  }
});

test('Tauri targets installable macOS, Windows, and Linux bundle formats', () => {
  const config = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  assert.deepEqual(config.bundle.targets, ['app', 'dmg', 'msi', 'nsis', 'deb', 'appimage']);
});

test('Windows icon fills its canvas and retains taskbar-size frames', () => {
  const source = join(repoRoot, 'apps', 'fm-desktop', 'src-tauri', 'app-icon-source-windows.png');
  const bounds = pngAlphaBounds(source);
  assert.ok((bounds.maxX - bounds.minX) / bounds.width >= 0.94);
  assert.ok((bounds.maxY - bounds.minY) / bounds.height >= 0.94);

  const ico = readFileSync(join(repoRoot, 'apps', 'fm-desktop', 'src-tauri', 'icons', 'icon.ico'));
  assert.equal(ico.readUInt16LE(2), 1);
  const frameCount = ico.readUInt16LE(4);
  const widths = Array.from({ length: frameCount }, (_, index) => ico[6 + index * 16] || 256);
  for (const required of [16, 24, 32, 48, 64, 256]) assert.ok(widths.includes(required));
});

test('Tauri windows enable native page zoom hotkeys', () => {
  const config = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  const capability = JSON.parse(
    read('apps', 'fm-desktop', 'src-tauri', 'capabilities', 'default.json'),
  );

  assert.equal(config.app.windows[0].zoomHotkeysEnabled, true);
  assert.ok(capability.permissions.includes('core:webview:allow-set-webview-zoom'));
});

test('desktop archive support statically links liblzma', () => {
  const workspaceCargo = read('Cargo.toml');
  assert.match(workspaceCargo, /xz2 = \{version = "0\.1", features = \["static"\]\}/);
});

test('pull-request CI builds desktop bundles without any signing credentials', () => {
  const ciText = workflowText('ci.yml');
  const ci = workflow('ci.yml');
  assert.deepEqual([...ci.jobs.desktop.strategy.matrix.os].sort(), [
    'macos-latest',
    'windows-latest',
  ]);
  assert.match(JSON.stringify(ci.jobs.desktop), /build:tauri/);
  assert.doesNotMatch(ciText, /APPLE_|WINDOWS_|CERTIFICATE|SIGNING|notariz/i);
});

test('protected release workflow signs updater artifacts and notarizes macOS packages', () => {
  const releaseText = workflowText('release-desktop.yml');
  const release = workflow('release-desktop.yml');
  assert.deepEqual(release.on.push.tags, ['v*']);
  assert.equal(release.on.workflow_dispatch.inputs.release_tag.required, true);
  assert.equal(release.on.workflow_dispatch.inputs.release_tag.type, 'string');
  assert.equal(release.on.pull_request, undefined);

  assert.equal(
    release.jobs.release.outputs.release_commit,
    `\${{ steps.validate-release-tag.outputs.commit }}`,
  );
  assert.equal(release.jobs.release.steps[0].with.ref, 'main');
  assert.equal(release.jobs.release.steps[0].with['fetch-depth'], 0);
  const validateTag = release.jobs.release.steps[1];
  assert.equal(validateTag.id, 'validate-release-tag');
  assert.match(validateTag.run, /git merge-base --is-ancestor/u);
  assert.equal(
    release.jobs.release.steps[2].with.ref,
    `\${{ steps.validate-release-tag.outputs.commit }}`,
  );
  assert.equal(release.jobs.release.steps[2].with.path, 'release-source');
  assert.equal(release.jobs.release.steps[2].with['fetch-depth'], 0);
  assert.equal(release.jobs.release.steps[3]['working-directory'], 'release-source');
  assert.match(release.jobs.release.steps[3].run, /check-desktop-release\.mjs/u);

  for (const jobName of ['macos', 'linux', 'windows', 'updater-manifest']) {
    const checkout = release.jobs[jobName].steps.find((step) =>
      step.uses?.startsWith('actions/checkout@'),
    );
    assert.equal(checkout?.with?.ref, `\${{ needs.release.outputs.release_commit }}`);
  }
  const createRelease = release.jobs.release.steps.find(
    (step) => step.uses === 'softprops/action-gh-release@v3',
  );
  assert.equal(createRelease.with.tag_name, `\${{ env.RELEASE_TAG }}`);
  assert.equal(
    createRelease.with.prerelease,
    `\${{ env.RELEASE_CHANNEL == 'beta' || vars.SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL == 'true' || contains(env.RELEASE_TAG, '-') }}`,
  );
  assert.equal(
    createRelease.with.make_latest,
    `\${{ (env.RELEASE_CHANNEL == 'beta' || vars.SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL == 'true' || contains(env.RELEASE_TAG, '-')) && 'false' || '' }}`,
  );
  assert.match(createRelease.with.body, /EXPERIMENTAL OPT-IN:/u);
  assert.match(createRelease.with.body, /has not completed the full qualification yet:/u);

  for (const jobName of ['macos', 'windows', 'linux']) {
    assert.equal(release.jobs[jobName].environment, 'desktop-release');
  }

  assert.match(releaseText, /secrets\.APPLE_CERTIFICATE/);
  assert.match(releaseText, /secrets\.APPLE_CERTIFICATE_PASSWORD/);
  assert.match(releaseText, /secrets\.APPLE_API_ISSUER/);
  assert.match(releaseText, /secrets\.APPLE_API_KEY/);
  assert.match(releaseText, /secrets\.APPLE_API_KEY_P8/);
  assert.match(releaseText, /secrets\.TAURI_SIGNING_PRIVATE_KEY/);
  assert.match(releaseText, /secrets\.TAURI_SIGNING_PRIVATE_KEY_PASSWORD/);
  assert.match(releaseText, /apple-actions\/import-codesign-certs@v7/);
  assert.match(releaseText, /DeveloperIDG2CA\.cer/);
  assert.match(releaseText, /f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a/);
  assert.match(releaseText, /Developer ID Application/);
  assert.match(releaseText, /codesign --verify/);
  assert.match(releaseText, /spctl --assess/);
  assert.match(releaseText, /stapler validate/);
  assert.match(releaseText, /--timeout 45m/);
  assert.match(releaseText, /--no-s3-acceleration/);
  assert.match(releaseText, /otool -L/);
  assert.match(releaseText, /Mach-O/);
  assert.match(releaseText, /System\/Library/);
  assert.match(releaseText, /external build-machine dependencies/);
  assert.equal(release.jobs.macos['timeout-minutes'], 120);

  const buildStep = release.jobs.macos.steps.find((step) =>
    /Build signed macOS bundles/.test(step.name ?? ''),
  );
  assert.ok(buildStep, 'expected a signed macOS build step');
  assert.equal(buildStep.env?.APPLE_API_ISSUER, undefined);
  assert.equal(buildStep.env?.APPLE_API_KEY, undefined);
  assert.doesNotMatch(releaseText, /WINDOWS_CERTIFICATE|signtool/i);
});

test('release workflow publishes signed macOS and unsigned Windows and Linux packages', () => {
  const releaseText = workflowText('release-desktop.yml');
  const release = workflow('release-desktop.yml');
  const homebrewText = workflowText('publish-homebrew.yml');
  const homebrew = workflow('publish-homebrew.yml');
  const chocolateyText = workflowText('publish-chocolatey.yml');
  const chocolatey = workflow('publish-chocolatey.yml');

  assert.deepEqual(
    release.jobs.macos.strategy.matrix.include.map(({ target, arch, suffix }) => [
      target,
      arch,
      suffix,
    ]),
    [
      ['aarch64-apple-darwin', 'arm64', 'aarch64'],
      ['x86_64-apple-darwin', 'x86_64', 'x64'],
    ],
  );
  assert.match(releaseText, /build:tauri --target "\$MACOS_TARGET" --features semantic-gemma/);
  assert.doesNotMatch(releaseText, /universal-apple-darwin/);
  const macBuild = release.jobs.macos.steps.find(
    (step) => step.name === 'Build signed macOS bundles',
  );
  assert.match(macBuild.run, /GEMMA_DESKTOP_EXPERIMENTAL.*true/su);
  assert.match(releaseText, /lipo -archs/);
  assert.equal(release.jobs.linux['runs-on'], 'ubuntu-22.04');
  assert.match(releaseText, /libwebkit2gtk-4\.1-dev/);
  assert.match(releaseText, /bundle\/deb\/\*\.deb/);
  assert.match(releaseText, /bundle\/appimage\/\*\.AppImage/);
  assert.match(releaseText, /bundle\/appimage\/\*\.AppImage\.sig/);
  assert.match(releaseText, /bundle\/macos\/\*\.app\.tar\.gz\.sig/);
  assert.match(releaseText, /bundle\/nsis\/\*-setup\.exe\.sig/);
  assert.deepEqual(release.jobs['updater-manifest'].needs, ['macos', 'linux', 'windows']);
  assert.match(releaseText, /generate-updater-manifest\.mjs/);
  assert.match(releaseText, /gh release upload "\$1" latest\.json --clobber/u);
  assert.deepEqual(release.jobs.homebrew.needs, ['macos', 'linux']);
  assert.equal(
    release.jobs.homebrew.if,
    `\${{ always() && github.event_name == 'workflow_dispatch' && inputs.channel == 'stable' && needs.macos.result == 'success' && needs.linux.result == 'success' && vars.SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL != 'true' && vars.SEMANTIC_GEMMA_NON_EXPERIMENTAL_APPROVED != 'true' }}`,
  );
  assert.equal(release.jobs.homebrew.uses, './.github/workflows/publish-homebrew.yml');
  assert.equal(homebrew.jobs.homebrew.environment, 'desktop-release');
  assert.equal(release.jobs.chocolatey.needs, 'windows');
  assert.equal(
    release.jobs.chocolatey.if,
    `\${{ always() && github.event_name == 'workflow_dispatch' && inputs.channel == 'stable' && needs.windows.result == 'success' && vars.SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL != 'true' && vars.SEMANTIC_GEMMA_NON_EXPERIMENTAL_APPROVED != 'true' }}`,
  );
  assert.equal(release.jobs.chocolatey.uses, './.github/workflows/publish-chocolatey.yml');
  assert.equal(release.jobs.chocolatey.with.release_tag, `\${{ inputs.release_tag }}`);
  assert.equal(chocolatey.jobs.chocolatey.environment, 'desktop-release');
  assert.ok(chocolatey.on.workflow_dispatch);
  assert.ok(chocolatey.on.workflow_call);
  assert.match(homebrewText, /vars\.HOMEBREW_TAP_REPOSITORY/);
  assert.match(homebrewText, /secrets\.HOMEBREW_TAP_TOKEN/);
  assert.match(chocolateyText, /secrets\.CHOCOLATEY_API_KEY/);
  assert.match(chocolateyText, /choco pack/);
  assert.match(chocolateyText, /choco push/);
  const chocolateyPush = chocolatey.jobs.chocolatey.steps.find(
    (step) => step.name === 'Push to the Chocolatey Community Repository',
  );
  assert.equal(chocolateyPush?.['continue-on-error'], undefined);
  assert.match(chocolateyPush?.run ?? '', /403 \\\(Forbidden\\\)/);
  assert.match(chocolateyPush?.run ?? '', /pending package version with no approved versions/i);
  assert.match(chocolateyPush?.run ?? '', /GITHUB_STEP_SUMMARY/);
  assert.doesNotMatch(chocolateyPush?.run ?? '', /exit 1/);
});

function updaterAssets(names) {
  const assets = scratchDirectory('updater-assets-');
  for (const name of [...names, 'Procyon_0.2.0_amd64.AppImage', 'Procyon_0.2.0_x64-setup.exe']) {
    writeFileSync(join(assets, name), name);
    writeFileSync(join(assets, `${name}.sig`), `signature of ${name}`);
  }
  return {
    assetsDirectory: assets,
    repository: 'erikvullings/procyon',
    tag: 'v0.2.0',
    version: '0.2.0',
  };
}

test('updater manifest points each Mac architecture at its own bundle', () => {
  const { platforms } = generateUpdaterManifest(
    updaterAssets(['Procyon_0.2.0_aarch64.app.tar.gz', 'Procyon_0.2.0_x64.app.tar.gz']),
  );
  assert.match(platforms['darwin-aarch64'].url, /\/Procyon_0\.2\.0_aarch64\.app\.tar\.gz$/);
  assert.equal(
    platforms['darwin-aarch64'].signature,
    'signature of Procyon_0.2.0_aarch64.app.tar.gz',
  );
  assert.match(platforms['darwin-x86_64'].url, /\/Procyon_0\.2\.0_x64\.app\.tar\.gz$/);
  assert.equal(platforms['darwin-x86_64'].signature, 'signature of Procyon_0.2.0_x64.app.tar.gz');
});

test('updater manifest refuses a release with only one Mac architecture', () => {
  for (const only of ['aarch64', 'x64']) {
    assert.throws(
      () => generateUpdaterManifest(updaterAssets([`Procyon_0.2.0_${only}.app.tar.gz`])),
      /macOS updater/,
    );
  }
});

test('updater manifest embeds signed versioned artifacts for every supported target', () => {
  const assets = scratchDirectory('updater-assets-');
  const artifacts = [
    ['Procyon.app.tar.gz', 'mac-signature'],
    ['Procyon_0.2.0_amd64.AppImage', 'linux-signature'],
    ['Procyon_0.2.0_x64-setup.exe', 'windows-signature'],
  ];
  for (const [name, signature] of artifacts) {
    writeFileSync(join(assets, name), name);
    writeFileSync(join(assets, `${name}.sig`), signature);
  }

  const manifest = generateUpdaterManifest({
    assetsDirectory: assets,
    repository: 'erikvullings/procyon',
    tag: 'v0.2.0',
    version: '0.2.0',
  });

  assert.equal(manifest.version, '0.2.0');
  assert.equal(manifest.platforms['darwin-aarch64'].signature, 'mac-signature');
  assert.deepEqual(manifest.platforms['darwin-aarch64'], manifest.platforms['darwin-x86_64']);
  assert.match(
    manifest.platforms['linux-x86_64'].url,
    /v0\.2\.0\/Procyon_0\.2\.0_amd64\.AppImage$/,
  );
  assert.equal(manifest.platforms['windows-x86_64'].signature, 'windows-signature');

  const output = join(assets, 'latest.json');
  execFileSync(
    'node',
    [
      'scripts/generate-updater-manifest.mjs',
      '--assets',
      assets,
      '--repository',
      'erikvullings/procyon',
      '--tag',
      'v0.2.0',
      '--version',
      '0.2.0',
      '--output',
      output,
    ],
    { cwd: repoRoot },
  );
  assert.deepEqual(JSON.parse(readFileSync(output)), manifest);
});

test('Gemma releases share the single updater channel and skip package managers', () => {
  const release = workflow('release-desktop.yml');
  for (const job of [
    release.jobs.release,
    release.jobs.macos,
    release.jobs.linux,
    release.jobs.windows,
  ]) {
    const guard = job.steps.find((step) =>
      /Require exact experimental Gemma/.test(step.name ?? ''),
    );
    assert.match(guard.run, /check-desktop-gemma-release\.mjs --release-source-revision/u);
  }
  const macBuild = release.jobs.macos.steps.find(
    (step) => step.name === 'Build signed macOS bundles',
  );
  const macVerify = release.jobs.macos.steps.find((step) =>
    /Verify signature, notarization/.test(step.name ?? ''),
  );
  assert.match(macBuild.run, /--target "\$MACOS_TARGET" --features semantic-gemma/u);
  assert.match(macBuild.run, /--target "\$MACOS_TARGET"\s*$/mu);
  // Each bundle holds its own architecture and nothing else.
  assert.match(macVerify.run, /test "\$ARCHITECTURES" = "\$MACOS_ARCH"/u);
  // biome-ignore lint/suspicious/noTemplateCurlyInString: a GitHub Actions expression
  assert.equal(release.jobs.macos.env.MACOS_TARGET, '${{ matrix.target }}');
  // biome-ignore lint/suspicious/noTemplateCurlyInString: a GitHub Actions expression
  assert.equal(release.jobs.macos.env.MACOS_ARCH, '${{ matrix.arch }}');
  const description = release.jobs.release.steps.find(
    (step) => step.uses === 'softprops/action-gh-release@v3',
  ).with;
  assert.match(description.prerelease, /SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL/u);
  assert.match(description.body, /Intel Macs run Procyon without semantic search/u);
  assert.doesNotMatch(description.body, /Apple Silicon \(arm64\) only/u);
  const updater = release.jobs['updater-manifest'];
  const publish = updater.steps.find((step) => step.name === 'Publish update endpoints');
  assert.match(publish.run, /publish updater-latest\n/u);
  assert.doesNotMatch(publish.run, /publish updater-gemma/u);
  for (const legacy of [
    'updater-gemma-experimental',
    'updater-gemma',
    'updater-gemma-risk-accepted',
  ]) {
    assert.match(publish.run, new RegExp(`\\b${legacy}\\b`, 'u'));
  }
  assert.match(publish.run, /gh release view "\$legacy"/u);
  assert.doesNotMatch(
    updater.steps.find((step) => step.name === 'Generate signed update metadata').run,
    /--experimental-gemma|--gemma-arm64-only/u,
  );
  assert.match(release.jobs.homebrew.if, /SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL != 'true'/u);
  assert.match(release.jobs.chocolatey.if, /SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL != 'true'/u);
  const stable = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  assert.match(stable.plugins.updater.endpoints[0], /updater-latest\/latest\.json$/u);
  for (const mode of [
    'GEMMA_DESKTOP_EXPERIMENTAL',
    'GEMMA_DESKTOP_NON_EXPERIMENTAL',
    'GEMMA_DESKTOP_OPT_IN',
  ]) {
    const generated = JSON.parse(
      execFileSync('node', ['scripts/build-tauri.mjs', '--print-config'], {
        cwd: repoRoot,
        env: { ...process.env, [mode]: 'true' },
        encoding: 'utf8',
      }),
    );
    assert.equal(
      generated.plugins,
      undefined,
      `${mode} must keep the single updater-latest channel`,
    );
  }
  assert.throws(
    () =>
      execFileSync('node', ['scripts/build-tauri.mjs', '--print-config'], {
        cwd: repoRoot,
        env: {
          ...process.env,
          GEMMA_DESKTOP_EXPERIMENTAL: 'true',
          GEMMA_DESKTOP_NON_EXPERIMENTAL: 'true',
        },
        encoding: 'utf8',
        stdio: 'pipe',
      }),
    /cannot be combined/u,
  );
});

test('desktop releases consume one approved semantic component release without rebuilding it', () => {
  const releaseText = workflowText('release-desktop.yml');
  const release = workflow('release-desktop.yml');
  for (const jobName of [
    'qualification-safety',
    'semantic-payloads',
    'semantic-catalogs',
    'semantic-installed-qualification',
    'semantic-collect',
    'semantic-publish',
  ]) {
    assert.equal(release.jobs[jobName], undefined);
  }
  assert.doesNotMatch(releaseText, /semantic:bundle:production/);
  assert.doesNotMatch(releaseText, /sign-semantic-catalog\.yml/);
  assert.doesNotMatch(releaseText, /check-semantic-release-preconditions\.mjs/);
  for (const [jobName, catalogTarget] of [
    ['macos', 'macos-aarch64'],
    ['windows', 'windows-x86_64'],
    ['linux', 'linux-x86_64'],
  ]) {
    const job = release.jobs[jobName];
    assert.equal(job.needs, 'release');
    assert.match(JSON.stringify(job), /fetch-approved-semantic-catalog\.mjs/);
    assert.match(JSON.stringify(job), new RegExp(catalogTarget));
    assert.match(JSON.stringify(job), /resources\/semantic/);
    assert.match(JSON.stringify(job), /export-semantic-verifying-key\.mjs/);
    assert.match(JSON.stringify(job), /verify-signature/);
    assert.match(JSON.stringify(job), /semantic-catalog\.pub/);
  }
  assert.match(releaseText, /vars\.SEMANTIC_CATALOG_VERIFYING_KEY_BASE64/);
});

test('semantic components qualify and publish exact retained artifacts independently', () => {
  const componentText = workflowText('release-semantic-components.yml');
  const component = workflow('release-semantic-components.yml');
  // Pushes to main only qualify (via the plan job); publication still needs an exact run ID.
  assert.deepEqual(component.on.push.branches, ['main']);
  assert.equal(component.on.push.tags, undefined);
  assert.match(component.jobs['semantic-payloads'].if, /needs\.plan\.outputs\.qualify == 'true'/);
  assert.match(component.jobs['semantic-publish'].if, /inputs\.qualification_run_id != ''/);
  assert.ok(component.on.workflow_dispatch);
  assert.ok(component.on.workflow_dispatch.inputs.release_tag.required);
  assert.ok(component.on.workflow_dispatch.inputs.qualification_run_id);
  assert.ok(component.on.workflow_dispatch.inputs.qualify_installed_gemma);
  assert.ok(component.on.workflow_dispatch.inputs.measure_installed_gemma);

  const payloads = component.jobs['semantic-payloads'];
  const catalogs = component.jobs['semantic-catalogs'];
  const collect = component.jobs['semantic-collect'];
  const publish = component.jobs['semantic-publish'];

  assert.match(payloads.if, /inputs\.qualification_run_id == ''/);
  assert.match(payloads.if, /inputs\.qualify_installed_gemma != true/);
  assert.match(payloads.if, /inputs\.measure_installed_gemma != true/);
  assert.deepEqual(payloads.strategy.matrix.include.map(({ target }) => target).sort(), [
    'linux-aarch64',
    'linux-x86_64',
    'macos-aarch64',
    'windows-x86_64',
  ]);
  assert.match(JSON.stringify(payloads), /semantic:bundle:production/);
  assert.match(JSON.stringify(payloads), /inputs\.release_tag/);
  assert.match(JSON.stringify(payloads), /qualify-semantic-payload\.mjs/);
  assert.equal(
    payloads.steps.find((step) => step.name === 'Build verified semantic release payloads')?.shell,
    'bash',
  );
  const msvcSetupIndex = payloads.steps.findIndex(
    (step) => step.name === 'Configure the MSVC tool environment',
  );
  const msvcLinkerIndex = payloads.steps.findIndex(
    (step) => step.name === 'Select the MSVC linker',
  );
  assert.ok(msvcLinkerIndex > msvcSetupIndex);
  const msvcLinker = payloads.steps[msvcLinkerIndex];
  assert.equal(msvcLinker.shell, 'pwsh');
  assert.match(msvcLinker.run, /VCToolsInstallDir/u);
  assert.match(msvcLinker.run, /CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER/u);
  assert.equal(catalogs.uses, './.github/workflows/sign-semantic-catalog.yml');
  assert.deepEqual(collect.needs, ['plan', 'semantic-payloads', 'semantic-catalogs']);
  assert.match(collect.if, /inputs\.qualification_run_id == ''/);
  assert.match(JSON.stringify(collect), /aggregate-semantic-production-evaluation\.mjs/);
  assert.match(JSON.stringify(collect), /create-semantic-component-release-manifest\.mjs/);
  assert.match(publish.if, /vars\.SEMANTIC_COMPONENTS_RELEASE_QUALIFIED == 'true'/);
  assert.match(publish.if, /inputs\.qualification_run_id != ''/);
  assert.match(publish.if, /vars\.SEMANTIC_GEMMA_EXPERIMENTAL_APPROVED == 'true'/);
  assert.match(publish.if, /vars\.SEMANTIC_GEMMA_NON_EXPERIMENTAL_APPROVED == 'true'/);
  assert.match(publish.if, /github\.ref == 'refs\/heads\/main'/);
  assert.equal(component.on.workflow_dispatch.inputs.approve_experimental_gemma.default, false);
  assert.equal(component.on.workflow_dispatch.inputs.approve_non_experimental_gemma.default, false);
  assert.match(publish.if, /inputs\.qualify_installed_gemma != true/);
  assert.match(publish.if, /inputs\.measure_installed_gemma != true/);
  assert.match(JSON.stringify(publish), /run-id/);
  assert.match(JSON.stringify(publish), /verify-semantic-component-release\.mjs/);
  assert.match(JSON.stringify(publish), /gh release create/);
  assert.match(JSON.stringify(publish), /--latest=false/);
  const candidateSelection = publish.steps.find(
    (step) => step.name === 'Select exact reviewed Gemma candidate',
  );
  const candidateDownload = publish.steps.find(
    (step) => step.name === 'Download exact Gemma candidate fingerprint lock',
  );
  assert.match(candidateSelection.run, /manifest\.decision !== "go"/u);
  assert.match(candidateSelection.run, /manifest\.sourceRevision === "d3f921f/u);
  assert.match(candidateDownload.with.name, /steps\.gemma_candidate\.outputs\.source_revision/u);
  assert.match(JSON.stringify(publish), /run\.head_sha !== candidate\.sourceRevision/u);
  assert.match(componentText, /semantic-component-release-v1\.json/);
  assert.match(componentText, /semantic-gemma-experimental-v1\.json/);

  const installed = component.jobs['installed-gemma-qualification'];
  assert.match(installed.if, /inputs\.qualify_installed_gemma == true/);
  assert.deepEqual(installed.strategy.matrix.include.map(({ target }) => target).sort(), [
    'linux-aarch64',
    'linux-x86_64',
    'macos-aarch64',
    'windows-x86_64',
  ]);
  assert.match(JSON.stringify(installed), /run-id.*installed_candidate_run_id/u);
  assert.match(
    JSON.stringify(installed),
    /semantic-component-candidate-.*installed_candidate_source_revision/u,
  );
  assert.match(JSON.stringify(installed), /qualify_semantic_lifecycle/u);
  assert.match(JSON.stringify(installed), /semantic_production_catalog/u);
  assert.match(JSON.stringify(installed), /ORT_LIB_PATH/u);
  assert.match(JSON.stringify(installed), /gemma-cpu\/\*\.json/u);
  assert.match(JSON.stringify(installed), /workerPeakRssBytes/u);
  assert.doesNotMatch(JSON.stringify(installed), /gh release create|SEMANTIC_CATALOG_SIGNING_KEY/u);
});

test('semantic release preconditions require a current four-target measured go', () => {
  const planned = JSON.parse(
    execFileSync('node', ['scripts/check-semantic-release-preconditions.mjs', '--print-plan'], {
      cwd: repoRoot,
      encoding: 'utf8',
    }),
  );
  assert.deepEqual(planned.arguments.slice(0, 7), [
    'run',
    '--quiet',
    '--locked',
    '-p',
    'fm-application',
    '--example',
    'validate_semantic_release_report',
  ]);
  assert.deepEqual(planned.arguments.slice(7, 11), [
    '--',
    '--policy',
    'production-stable',
    join(repoRoot, 'docs', 'evaluations', 'semantic-production-v1.json'),
  ]);

  const alphaPlan = JSON.parse(
    execFileSync(
      'node',
      [
        'scripts/check-semantic-release-preconditions.mjs',
        '--policy',
        'experimental-alpha',
        '--print-plan',
      ],
      { cwd: repoRoot, encoding: 'utf8' },
    ),
  );
  assert.deepEqual(alphaPlan.arguments.slice(7, 10), ['--', '--policy', 'experimental-alpha']);
  assert.match(
    read('scripts', 'check-semantic-release-preconditions.mjs'),
    /semantic \$\{evidencePolicy\} go decision/u,
  );
  const unknownPolicy = spawnSync(
    'node',
    ['scripts/check-semantic-release-preconditions.mjs', '--policy', 'alpha'],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  assert.notEqual(unknownPolicy.status, 0);
  assert.match(
    `${unknownPolicy.stdout}${unknownPolicy.stderr}`,
    /unsupported semantic evidence policy/i,
  );

  const current = spawnSync('node', ['scripts/check-semantic-release-preconditions.mjs'], {
    cwd: repoRoot,
    encoding: 'utf8',
  });
  assert.notEqual(current.status, 0);
  assert.match(`${current.stdout}${current.stderr}`, /not a measured, four-target go/i);

  const outputRoot = scratchDirectory('semantic-evaluation-report-');
  const forged = JSON.parse(read('docs', 'evaluations', 'semantic-production-v1.json'));
  forged.evidencePolicy = 'experimental-alpha';
  forged.decision = 'go';
  forged.productionMeasurement = true;
  forged.blockingReasons = [];
  forged.measurements = [{}, {}, {}, {}];
  const forgedPath = join(outputRoot, 'forged-go.json');
  writeFileSync(forgedPath, JSON.stringify(forged));
  const forgedResult = spawnSync(
    'node',
    [
      'scripts/check-semantic-release-preconditions.mjs',
      '--policy',
      'experimental-alpha',
      '--report',
      forgedPath,
    ],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  assert.notEqual(forgedResult.status, 0);
  assert.match(`${forgedResult.stdout}${forgedResult.stderr}`, /does not support a go/i);

  const approvedMismatch = { ...forged, measurementBasis: 'different reviewed evidence' };
  const approvedPath = join(outputRoot, 'approved.json');
  writeFileSync(approvedPath, JSON.stringify(approvedMismatch));
  const mismatch = spawnSync(
    'node',
    [
      'scripts/check-semantic-release-preconditions.mjs',
      '--report',
      forgedPath,
      '--approved-report',
      approvedPath,
    ],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  assert.notEqual(mismatch.status, 0);
});

test('release desktop builds fail closed without a measured knowledge-search go decision', () => {
  const release = workflow('release-desktop.yml');
  const releaseText = workflowText('release-desktop.yml');

  for (const jobName of ['macos', 'linux', 'windows']) {
    const steps = release.jobs[jobName].steps ?? [];
    const qualification = steps.findIndex((step) =>
      /export-knowledge-release-qualification\.mjs/.test(step.run ?? ''),
    );
    const preconditions = steps.findIndex((step) =>
      /check-knowledge-search-preconditions\.mjs/.test(step.run ?? ''),
    );
    const build = steps.findIndex((step) => /build:tauri/.test(step.run ?? ''));

    assert.ok(qualification >= 0, `${jobName} must record the knowledge-search decision`);
    assert.ok(preconditions >= 0, `${jobName} must verify the full-text preconditions`);
    assert.ok(build >= 0, `${jobName} must build the desktop bundle`);
    assert.ok(qualification < build, `${jobName} must decide before it builds`);
    assert.ok(preconditions < build, `${jobName} must verify before it builds`);

    // The compiled flag is decided by the script from the protected variable,
    // so the step itself is unconditional and cannot be bypassed by a dispatch.
    assert.equal(steps[qualification].if, undefined);
    assert.equal(
      steps[qualification].env?.KNOWLEDGE_SEARCH_RELEASE_QUALIFIED,
      // biome-ignore lint/suspicious/noTemplateCurlyInString: GitHub Actions expression syntax.
      '${{ vars.KNOWLEDGE_SEARCH_RELEASE_QUALIFIED }}',
    );
    // The expensive supported-platform checks run whenever the release owner
    // explicitly exposes the experimental feature.
    assert.equal(steps[preconditions].if, "vars.KNOWLEDGE_SEARCH_RELEASE_QUALIFIED == 'true'");
    assert.doesNotMatch(steps[preconditions].if, /workflow_dispatch/);
    assert.match(steps[preconditions].run, /--allow-unqualified/);
  }

  // The existing semantic gate keeps its own, separate variable and behaviour.
  assert.match(releaseText, /vars\.SEMANTIC_RELEASE_QUALIFIED == 'true'/);
  assert.match(releaseText, /vars\.KNOWLEDGE_SEARCH_RELEASE_QUALIFIED/);
});

test('Gemma desktop packaging requires a separately approved signed four-target candidate', () => {
  const release = workflow('release-desktop.yml');
  assert.equal(release.jobs.release.environment, 'desktop-release');
  const releaseSteps = release.jobs.release.steps;
  const releaseApproval = releaseSteps.findIndex((step) =>
    /check-desktop-gemma-release\.mjs/u.test(step.run ?? ''),
  );
  const publish = releaseSteps.findIndex((step) => step.uses === 'softprops/action-gh-release@v3');
  assert.ok(releaseApproval >= 0 && releaseApproval < publish);
  assert.equal(
    releaseSteps[releaseApproval].if,
    "vars.SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL == 'true'",
  );
  assert.match(
    releaseSteps[releaseApproval].run,
    /--release-source-revision "\$RELEASE_SOURCE_REVISION"/u,
  );
  assert.equal(
    releaseSteps[releaseApproval].env.RELEASE_SOURCE_REVISION,
    `\${{ steps.validate-release-tag.outputs.commit }}`,
  );
  const qualifiedReleaseApproval = releaseSteps.findIndex((step) =>
    /check-qualified-gemma-release\.mjs --desktop/u.test(step.run ?? ''),
  );
  const rejectAmbiguousModes = releaseSteps.findIndex((step) =>
    /Select the Gemma release mode/u.test(step.name ?? ''),
  );
  assert.ok(rejectAmbiguousModes >= 0 && rejectAmbiguousModes < publish);
  assert.ok(qualifiedReleaseApproval >= 0 && qualifiedReleaseApproval < publish);
  assert.equal(
    releaseSteps[qualifiedReleaseApproval].if,
    "vars.SEMANTIC_GEMMA_NON_EXPERIMENTAL_APPROVED == 'true'",
  );
  assert.match(
    releaseSteps[qualifiedReleaseApproval].run,
    /--release-source-revision "\$RELEASE_SOURCE_REVISION"/u,
  );
  assert.equal(
    releaseSteps[qualifiedReleaseApproval].env.RELEASE_SOURCE_REVISION,
    `\${{ steps.validate-release-tag.outputs.commit }}`,
  );
  const optInReleaseApproval = releaseSteps.findIndex((step) =>
    /gemma-opt-in\.mjs --desktop/u.test(step.run ?? ''),
  );
  assert.ok(optInReleaseApproval >= 0 && optInReleaseApproval < publish);
  assert.equal(releaseSteps[optInReleaseApproval].if, "steps.gemma-mode.outputs.opt_in == 'true'");
  assert.match(
    releaseSteps[optInReleaseApproval].run,
    /--target macos-aarch64 --release-source-revision "\$RELEASE_SOURCE_REVISION"/u,
  );
  for (const jobName of ['macos', 'linux', 'windows']) {
    const steps = release.jobs[jobName].steps;
    const checkout = steps.find((step) => step.uses?.startsWith('actions/checkout@'));
    assert.equal(checkout.with['fetch-depth'], 0);
    const approval = steps.findIndex((step) =>
      /check-desktop-gemma-release\.mjs/u.test(step.run ?? ''),
    );
    const experimental = steps.findIndex((step) =>
      /fetch-approved-semantic-catalog\.mjs[\s\S]*semantic-gemma-experimental-v1\.json/u.test(
        step.run ?? '',
      ),
    );
    const signature = steps.findIndex((step) =>
      /semantic_production_catalog[\s\S]*verify-signature/u.test(step.run ?? ''),
    );
    const build = steps.findIndex((step) => /build:tauri/u.test(step.run ?? ''));
    assert.ok(
      approval >= 0 && approval < experimental && experimental < signature && signature < build,
    );
    assert.equal(steps[approval].if, "vars.SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL == 'true'");
    assert.match(steps[approval].run, /--release-source-revision "\$RELEASE_SOURCE_REVISION"/u);
    assert.equal(
      steps[approval].env.RELEASE_SOURCE_REVISION,
      `\${{ needs.release.outputs.release_commit }}`,
    );
    assert.match(steps[build].run, /--features semantic-gemma/u);
    assert.match(steps[build].run, /GEMMA_DESKTOP_EXPERIMENTAL.*true/u);
    assert.match(steps[experimental].if, /SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL/u);
    const qualified = steps.findIndex((step) =>
      /fetch-approved-semantic-catalog\.mjs[\s\S]*semantic-gemma-qualified-v1\.json/u.test(
        step.run ?? '',
      ),
    );
    const qualifiedApproval = steps.findIndex((step) =>
      /check-qualified-gemma-release\.mjs --desktop/u.test(step.run ?? ''),
    );
    assert.ok(qualifiedApproval >= 0 && qualifiedApproval < qualified && qualified < signature);
    assert.equal(
      steps[qualifiedApproval].if,
      "vars.SEMANTIC_GEMMA_NON_EXPERIMENTAL_APPROVED == 'true'",
    );
    assert.equal(steps[qualifiedApproval].shell, 'bash');
    assert.match(
      steps[qualifiedApproval].run,
      /--release-source-revision "\$RELEASE_SOURCE_REVISION"/u,
    );
    assert.equal(
      steps[qualifiedApproval].env.RELEASE_SOURCE_REVISION,
      `\${{ needs.release.outputs.release_commit }}`,
    );
    assert.match(steps[build].run, /GEMMA_DESKTOP_NON_EXPERIMENTAL.*true/u);
    assert.match(JSON.stringify(steps[build].env), /VITE_GEMMA_QUALIFIED/u);
    const optIn = steps.findIndex((step) =>
      /fetch-approved-semantic-catalog\.mjs[\s\S]*semantic-gemma-opt-in-v1\.json/u.test(
        step.run ?? '',
      ),
    );
    const optInApproval = steps.findIndex((step) =>
      /gemma-opt-in\.mjs --desktop/u.test(step.run ?? ''),
    );
    assert.ok(
      optInApproval >= 0 && optInApproval < optIn && optIn < signature && signature < build,
      `${jobName}: opt-in approval, catalog, signature, and build steps are out of order`,
    );
    assert.match(
      steps[optInApproval].run,
      new RegExp(
        `--target ${jobName === 'macos' ? 'macos-aarch64' : `${jobName}-x86_64`} --release-source-revision`,
        'u',
      ),
    );
    assert.equal(steps[optIn].if, "needs.release.outputs.gemma_opt_in == 'true'");
    assert.equal(steps[build].env.VITE_GEMMA_OPT_IN, `\${{ needs.release.outputs.gemma_opt_in }}`);
    assert.equal(steps[build].env.GEMMA_DESKTOP_OPT_IN, steps[build].env.VITE_GEMMA_OPT_IN);
  }
});

test('Gemma desktop package smoke covers the Linux ARM worker target', () => {
  const ci = workflow('ci.yml');
  assert.ok(ci.jobs['gemma-desktop'].strategy.matrix.os.includes('ubuntu-24.04-arm'));
  const linuxDependencies = ci.jobs['gemma-desktop'].steps.find(
    (step) => step.name === 'Install Linux build and virtual-display dependencies',
  );
  assert.match(linuxDependencies.run, /\bxdg-utils\b/u);
});

test('knowledge qualification exporter compiles the flag only for an exact visibility decision', () => {
  const outputRoot = scratchDirectory('knowledge-qualification-');

  function exportQualification(value) {
    const environmentFile = join(outputRoot, `github-${value ?? 'unset'}.env`);
    writeFileSync(environmentFile, '');
    const env = { ...process.env };
    delete env.KNOWLEDGE_SEARCH_RELEASE_QUALIFIED;
    if (value !== undefined) env.KNOWLEDGE_SEARCH_RELEASE_QUALIFIED = value;
    const stdout = execFileSync(
      'node',
      ['scripts/export-knowledge-release-qualification.mjs', environmentFile],
      { cwd: repoRoot, env, encoding: 'utf8' },
    );
    return { written: readFileSync(environmentFile, 'utf8'), stdout };
  }

  // Unset and an explicit no-go both fail closed: nothing is compiled in.
  for (const value of [undefined, '', 'false']) {
    const { written, stdout } = exportQualification(value);
    assert.equal(written, '');
    assert.match(stdout, /not production visible/i);
  }

  const qualified = exportQualification('true');
  assert.equal(qualified.written, 'PROCYON_KNOWLEDGE_SEARCH_RELEASE_QUALIFIED=true\n');

  // An ambiguous value is a configuration error, never a silent go.
  for (const value of ['TRUE', '1', 'yes', ' true']) {
    assert.throws(
      () => exportQualification(value),
      /Command failed/,
      `${value} must not qualify a release`,
    );
  }
});

test('knowledge release preconditions run the supported-platform full-text lifecycle tests', () => {
  const planned = JSON.parse(
    execFileSync('node', ['scripts/check-knowledge-search-preconditions.mjs', '--print-plan'], {
      cwd: repoRoot,
      encoding: 'utf8',
    }),
  );
  const storage = read('crates', 'fm-semantic-worker', 'src', 'zvec_storage.rs');

  assert.equal(planned.command, 'cargo');
  assert.deepEqual(planned.reportValidator.arguments.slice(0, 7), [
    'run',
    '--quiet',
    '--locked',
    '-p',
    'fm-application',
    '--example',
    'validate_knowledge_release_report',
  ]);
  assert.ok(planned.commonArguments.includes('--features'));
  assert.ok(planned.commonArguments.includes('zvec'));
  assert.deepEqual(planned.commonArguments.slice(0, 5), [
    'test',
    '--locked',
    '-p',
    'fm-semantic-worker',
    '--lib',
  ]);
  assert.equal(planned.invocations.length, planned.tests.length);
  assert.ok(
    planned.tests.some((name) => /migrat/.test(name)),
    'migration coverage is required',
  );
  assert.ok(
    planned.tests.some((name) => /full_text/.test(name)),
    'full-text lifecycle coverage is required',
  );
  for (const [index, name] of planned.tests.entries()) {
    const [, unqualified] = name.split('zvec_storage::tests::');
    assert.match(
      storage,
      new RegExp(`fn ${unqualified}\\(`),
      `${name} must exist in the Zvec storage tests`,
    );
    assert.deepEqual(planned.invocations[index].slice(-3), ['--', '--exact', name]);
  }
});

test('knowledge release preconditions require a repository-recorded measured go', () => {
  const current = spawnSync(
    'node',
    ['scripts/check-knowledge-search-preconditions.mjs', '--check-report'],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  assert.notEqual(current.status, 0);
  assert.match(`${current.stdout}${current.stderr}`, /not a measured go/i);

  const outputRoot = scratchDirectory('knowledge-report-');
  const reports = [
    {
      name: 'unmeasured-go',
      value: { decision: 'go', productionMeasurement: false, blockingReasons: [] },
      accepted: false,
    },
    {
      name: 'blocked-go',
      value: {
        decision: 'go',
        productionMeasurement: true,
        blockingReasons: ['supported-platform evidence missing'],
      },
      accepted: false,
    },
  ];
  for (const candidate of reports) {
    const report = join(outputRoot, `${candidate.name}.json`);
    writeFileSync(report, JSON.stringify(candidate.value));
    const result = spawnSync(
      'node',
      ['scripts/check-knowledge-search-preconditions.mjs', '--check-report', '--report', report],
      { cwd: repoRoot, encoding: 'utf8' },
    );
    assert.equal(result.status === 0, candidate.accepted, candidate.name);
  }

  const forged = JSON.parse(read('docs', 'evaluations', 'knowledge-retrieval-v1.json'));
  forged.decision = 'go';
  forged.productionMeasurement = true;
  forged.blockingReasons = [];
  const report = join(outputRoot, 'forged-go.json');
  writeFileSync(report, JSON.stringify(forged));
  const forgedResult = spawnSync(
    'node',
    ['scripts/check-knowledge-search-preconditions.mjs', '--check-report', '--report', report],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  assert.notEqual(forgedResult.status, 0);
  assert.match(`${forgedResult.stdout}${forgedResult.stderr}`, /evidence does not support a go/i);

  const experimentalOverride = spawnSync(
    'node',
    ['scripts/check-knowledge-search-preconditions.mjs', '--check-report', '--allow-unqualified'],
    { cwd: repoRoot, encoding: 'utf8' },
  );
  assert.equal(experimentalOverride.status, 0);
  assert.match(
    `${experimentalOverride.stdout}${experimentalOverride.stderr}`,
    /explicit experimental release-owner override/i,
  );
});

test('developer semantic bundle exposes the native runtime under its loader filename', () => {
  const outputRoot = scratchDirectory('semantic-runtime-alias-');
  for (const [platform, library] of [
    ['darwin', 'libzvec_c_api.dylib'],
    ['linux', 'libzvec_c_api.so'],
    ['win32', 'zvec_c_api.dll'],
  ]) {
    const source = join(outputRoot, platform, 'build', `content-addressed-${library}`);
    const bundle = join(outputRoot, platform, 'bundle');
    mkdirSync(dirname(source), { recursive: true });
    mkdirSync(join(bundle, 'artifacts'), { recursive: true });
    writeFileSync(source, `native-runtime-${platform}`);

    const alias = installNativeRuntimeAlias(source, bundle, platform);

    assert.equal(alias, join(bundle, 'artifacts', library));
    assert.equal(readFileSync(alias, 'utf8'), `native-runtime-${platform}`);
  }
});

test('release verification key exporter writes only a validated public key as hex', () => {
  const outputRoot = mkdtempSync(join(tmpdir(), 'procyon-semantic-key-'));
  const environmentFile = join(outputRoot, 'github.env');
  const publicKeyFile = join(outputRoot, 'semantic-catalog.pub');
  const signingKeyFile = join(outputRoot, 'semantic-catalog.key');
  const key = Buffer.alloc(32, 0x2a);
  const signingKey = Buffer.alloc(32, 0x3b);

  execFileSync(
    'node',
    ['scripts/export-semantic-verifying-key.mjs', environmentFile, publicKeyFile, signingKeyFile],
    {
      cwd: repoRoot,
      env: {
        ...process.env,
        VERIFYING_KEY_BASE64: key.toString('base64'),
        SIGNING_KEY_BASE64: signingKey.toString('base64'),
      },
    },
  );

  assert.equal(
    readFileSync(environmentFile, 'utf8'),
    `PROCYON_SEMANTIC_CATALOG_VERIFYING_KEY_HEX=${key.toString('hex')}\n`,
  );
  assert.deepEqual(readFileSync(publicKeyFile), key);
  assert.deepEqual(readFileSync(signingKeyFile), signingKey);
  assert.throws(
    () =>
      execFileSync('node', ['scripts/export-semantic-verifying-key.mjs', environmentFile], {
        cwd: repoRoot,
        env: {
          ...process.env,
          VERIFYING_KEY_BASE64: Buffer.alloc(31).toString('base64'),
        },
        stdio: 'pipe',
      }),
    /Command failed/,
  );
});

test('package-manager generator creates a Homebrew cask and Chocolatey installer package', () => {
  const outputRoot = mkdtempSync(join(tmpdir(), 'procyon-packages-'));
  const checksum = 'a'.repeat(64);
  const commonArgs = ['--version', '1.2.3', '--sha256', checksum, '--repository', 'example/fm'];

  const caskPath = join(outputRoot, 'Casks', 'procyon.rb');
  execFileSync(
    'node',
    [
      'scripts/generate-package-manager-files.mjs',
      'homebrew',
      ...commonArgs,
      '--asset',
      'Procyon_1.2.3_universal.dmg',
      '--linux-sha256',
      'b'.repeat(64),
      '--linux-asset',
      'Procyon_1.2.3_amd64.AppImage',
      '--output',
      caskPath,
    ],
    { cwd: repoRoot },
  );
  const cask = readFileSync(caskPath, 'utf8');
  assert.match(cask, /cask "procyon" do/);
  assert.match(cask, /version "1\.2\.3"/);
  assert.match(cask, new RegExp(`sha256 "${checksum}"`));
  assert.match(
    cask,
    /os macos: "Procyon_1\.2\.3_universal\.dmg", linux: "Procyon_1\.2\.3_amd64\.AppImage"/,
  );
  assert.match(cask, /releases\/download\/v1\.2\.3\/#\{os\}/);
  assert.match(cask, /app "Procyon\.app"/);
  assert.match(cask, /binary "#{appdir}\/Procyon\.app\/Contents\/Resources\/procyon"/);
  assert.match(cask, /zap trash: \[/);
  assert.match(cask, /"~\/Library\/Application Support\/procyon"/);
  assert.match(cask, /on_linux do/);
  assert.match(cask, new RegExp(`sha256 "${'b'.repeat(64)}"`));
  assert.match(cask, /app_image "Procyon_1\.2\.3_amd64\.AppImage", target: "Procyon\.AppImage"/);

  const tauriConfig = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  assert.equal(tauriConfig.bundle.resources['resources/procyon'], 'procyon');
  assert.equal(tauriConfig.bundle.resources['resources/semantic'], 'semantic');
  assert.notEqual(
    statSync(join(repoRoot, 'apps/fm-desktop/src-tauri/resources/procyon')).mode & 0o111,
    0,
  );

  const chocolateyDir = join(outputRoot, 'chocolatey');
  execFileSync(
    'node',
    [
      'scripts/generate-package-manager-files.mjs',
      'chocolatey',
      ...commonArgs,
      '--asset',
      'Procyon_1.2.3_x64-setup.exe',
      '--output',
      chocolateyDir,
    ],
    { cwd: repoRoot },
  );
  const nuspec = readFileSync(join(chocolateyDir, 'procyon.nuspec'), 'utf8');
  const install = readFileSync(join(chocolateyDir, 'tools', 'chocolateyinstall.ps1'), 'utf8');
  assert.match(nuspec, /<id>procyon<\/id>/);
  // The namespace is the one Chocolatey accepts; the summary is the current package positioning.
  assert.match(nuspec, /nuspec\.xsd"/);
  assert.match(nuspec, /packaging\/2011\/08\/nuspec\.xsd/);
  assert.match(
    nuspec,
    /<summary>Keyboard-first dual-pane file manager for local, remote and cloud storage, with optional AI assistance\.<\/summary>/,
  );
  assert.match(nuspec, /<version>1\.2\.3<\/version>/);
  assert.match(nuspec, /<authors>Erik Vullings<\/authors>/);
  assert.match(nuspec, /<owners>Erik Vullings<\/owners>/);
  assert.match(nuspec, /<copyright>Copyright \(c\) 2026 Erik Vullings<\/copyright>/);
  assert.match(nuspec, /<projectUrl>https:\/\/erikvullings\.github\.io\/procyon\/<\/projectUrl>/);
  assert.match(nuspec, /<projectSourceUrl>https:\/\/github\.com\/example\/fm<\/projectSourceUrl>/);
  assert.match(
    nuspec,
    /<licenseUrl>https:\/\/github\.com\/example\/fm\/blob\/main\/LICENSE<\/licenseUrl>/,
  );
  assert.doesNotMatch(nuspec, /<license(?:\s|>)/);
  assert.match(
    nuspec,
    /<iconUrl>https:\/\/cdn\.jsdelivr\.net\/gh\/example\/fm@v1\.2\.3\/apps\/fm-desktop\/src-tauri\/icons\/icon\.png<\/iconUrl>/,
  );
  assert.match(nuspec, /releases\/tag\/v1\.2\.3/);
  assert.match(install, /Install-ChocolateyPackage @packageArgs/);
  assert.match(install, /Install-BinFile -Name 'procyon' -Path \$executable -UseStart/);
  assert.match(
    readFileSync(join(chocolateyDir, 'tools', 'chocolateyuninstall.ps1'), 'utf8'),
    /Uninstall-BinFile -Name 'procyon'/,
  );
  assert.match(install, /silentArgs\s*= '\/S'/);
  assert.match(install, new RegExp(`checksum64\\s+= '${checksum}'`));
});

test('the procyon launcher hands its arguments and working directory to the bundle binary', {
  skip: process.platform === 'win32',
}, async (t) => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'procyon-launcher-')));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const contents = join(root, 'Procyon.app', 'Contents');
  mkdirSync(join(contents, 'MacOS'), { recursive: true });
  mkdirSync(join(contents, 'Resources'));
  mkdirSync(join(root, 'bin'));
  mkdirSync(join(root, 'work'));
  const launcher = join(contents, 'Resources', 'procyon');
  copyFileSync(join(repoRoot, 'apps/fm-desktop/src-tauri/resources/procyon'), launcher);
  chmodSync(launcher, 0o755);
  const record = join(root, 'record');
  writeFileSync(
    join(contents, 'MacOS', 'Procyon'),
    `#!/bin/sh\n{ pwd; printf '%s\\n' "$@"; } > "${record}.tmp" && mv "${record}.tmp" "${record}"\n`,
    { mode: 0o755 },
  );
  // Homebrew and "Install command line tool" both reach the script through a symlink.
  symlinkSync(launcher, join(root, 'bin', 'procyon'));

  execFileSync(join(root, 'bin', 'procyon'), ['--new-window', 'a folder'], {
    cwd: join(root, 'work'),
  });

  for (let attempt = 0; attempt < 100 && !existsSync(record); attempt += 1) {
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.deepEqual(readFileSync(record, 'utf8').trimEnd().split('\n'), [
    join(root, 'work'),
    '--new-window',
    'a folder',
  ]);
});

test('the Debian package puts a procyon command on PATH', () => {
  const tauriConfig = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));

  assert.equal(tauriConfig.bundle.linux.deb.files['/usr/bin/procyon'], 'resources/procyon-linux');
  const launcher = join(repoRoot, 'apps/fm-desktop/src-tauri/resources/procyon-linux');
  assert.match(readFileSync(launcher, 'utf8'), /exec "\$\(dirname "\$0"\)\/Procyon" "\$@"/);
  assert.notEqual(statSync(launcher).mode & 0o111, 0);
});

test('Chocolatey nuspec uses dotted version identifiers, not our hyphenated pre-release suffix', () => {
  const outputRoot = mkdtempSync(join(tmpdir(), 'procyon-packages-'));
  const checksum = 'b'.repeat(64);
  const chocolateyDir = join(outputRoot, 'chocolatey');
  execFileSync(
    'node',
    [
      'scripts/generate-package-manager-files.mjs',
      'chocolatey',
      '--version',
      '0.1.0-6',
      '--sha256',
      checksum,
      '--repository',
      'example/fm',
      '--asset',
      'Procyon_0.1.0-6_x64-setup.exe',
      '--output',
      chocolateyDir,
    ],
    { cwd: repoRoot },
  );
  const nuspec = readFileSync(join(chocolateyDir, 'procyon.nuspec'), 'utf8');
  assert.match(nuspec, /<version>0\.1\.0\.6<\/version>/);
  assert.doesNotMatch(nuspec, /<version>0\.1\.0-6<\/version>/);
  // The GitHub release/tag/asset names keep the hyphenated version - only the nuspec's own
  // <version> (and therefore the resulting .nupkg filename) needs the dotted form.
  assert.match(nuspec, /releases\/tag\/v0\.1\.0-6/);
});

test('desktop CI runs platform packaging smoke tests after building', () => {
  const desktop = workflow('ci.yml').jobs.desktop;
  const commands = (desktop.steps ?? [])
    .map((step) => step.run)
    .filter((command) => typeof command === 'string');
  assert.ok(commands.some((command) => /smoke-desktop-package\.mjs/.test(command)));
});

test('native SPA CI checks smoke-enabled installed bundles on all desktop platforms', () => {
  const native = workflow('ci.yml').jobs['native-spa-smoke'];
  // The matrix is a `fromJSON` expression: all three on a push or a `full-ci` pull request.
  const expression = String(native.strategy.matrix.os);
  for (const os of ['macos-latest', 'ubuntu-latest', 'windows-latest']) {
    assert.ok(expression.includes(`"${os}"`), `expected ${os} in ${expression}`);
  }
  const commands = native.steps.map((step) => step.run).filter((run) => typeof run === 'string');
  assert.ok(
    commands.some((run) =>
      /build-tauri\.mjs --features native-spa-smoke --config tauri\.native-spa-smoke\.conf\.json --bundles/.test(
        run,
      ),
    ),
  );
  assert.ok(commands.some((run) => /smoke-desktop-package\.mjs --native-spa/.test(run)));
  const smokeConfig = JSON.parse(
    read('apps', 'fm-desktop', 'src-tauri', 'tauri.native-spa-smoke.conf.json'),
  );
  assert.equal(smokeConfig.identifier, 'nl.erikvullings.procyon.native-spa-smoke');
  const packageSmoke = read('scripts', 'smoke-desktop-package.mjs');
  assert.match(packageSmoke, /assertBundledSvgo\(root\)/);
  assert.match(packageSmoke, /realpathSync\(tmpdir\(\)\)/);
  assert.match(packageSmoke, /smoke-native-spa\.mjs/);
  assert.match(packageSmoke, /'--bundled'/);
  assert.match(read('scripts', 'smoke-native-spa.mjs'), /bundledAssetsSelected/);
});

test('desktop package smoke crosses native installer boundaries and retains isolated logs', () => {
  const smoke = read('scripts', 'smoke-desktop-package.mjs');
  assert.match(smoke, /hdiutil.*attach/s);
  assert.match(smoke, /msiexec\.exe/);
  assert.match(smoke, /dpkg-deb/);
  assert.match(smoke, /--appimage-extract/);
  assert.match(smoke, /xvfb-run/);
  assert.match(smoke, /metadata\.isFile\(\)/);
  assert.match(smoke, /metadata\.mode & 0o111/);
  assert.match(smoke, /lstatSync\(right\)\.size - lstatSync\(left\)\.size/);
  assert.match(smoke, /FM_LOG_FILE/);
  assert.match(smoke, /PROCYON_QUALIFICATION_EVIDENCE_ROOT/);
  assert.match(smoke, /PROCYON_QUALIFICATION_CATALOG_DIRECTORY/);
  assert.match(smoke, /installed semantic\/\$\{name\} differs/);
});

test('semantic component qualification retains portable lifecycle and privacy evidence', () => {
  const qualification = read('scripts', 'qualify-semantic-payload.mjs');
  const payloads = workflow('release-semantic-components.yml').jobs['semantic-payloads'];

  assert.match(qualification, /\brmSync\(canaryFile, \{ force: true \}\)/);
  assert.match(
    qualification,
    /\bcpSync\(collected, path\.join\(qualificationRoot, 'safe-evidence'\)/,
  );
  assert.match(JSON.stringify(payloads), /qualify-semantic-payload\.mjs/);
  assert.doesNotMatch(JSON.stringify(payloads), /qualify-semantic-installed\.mjs/);
});

test('README documents release versioning, package managers, smoke checks, and signed updates', () => {
  const readme = read('README.md');
  assert.match(readme, /## Desktop releases/);
  assert.match(readme, /Cargo\.toml/);
  assert.match(readme, /v<version>/);
  assert.match(readme, /release notes/i);
  assert.match(readme, /Developer ID Application/i);
  assert.match(readme, /notariz/i);
  assert.match(readme, /SmartScreen/i);
  assert.match(readme, /APPLE_CERTIFICATE/);
  assert.match(readme, /APPLE_API_KEY_P8/);
  assert.doesNotMatch(readme, /APPLE_ID|APPLE_PASSWORD|APPLE_TEAM_ID|WINDOWS_CERTIFICATE/);
  assert.match(readme, /manual smoke/i);
  assert.match(readme, /brew install --cask/);
  assert.match(readme, /choco install procyon/);
  assert.match(readme, /HOMEBREW_TAP_TOKEN/);
  assert.match(readme, /CHOCOLATEY_API_KEY/);
  assert.match(readme, /verify signed update artifacts/i);
  assert.match(readme, /TAURI_SIGNING_PRIVATE_KEY/);
  assert.match(readme, /\.deb/);
  assert.match(readme, /AppImage/);
});

test('Homebrew cask picks the dmg of the Mac architecture', () => {
  const caskPath = join(scratchDirectory('procyon-cask-'), 'procyon.rb');
  execFileSync(
    'node',
    [
      'scripts/generate-package-manager-files.mjs',
      'homebrew',
      '--version',
      '1.2.3',
      '--repository',
      'example/fm',
      '--sha256',
      'a'.repeat(64),
      '--asset',
      'Procyon_1.2.3_aarch64.dmg',
      '--intel-sha256',
      'c'.repeat(64),
      '--intel-asset',
      'Procyon_1.2.3_x64.dmg',
      '--linux-sha256',
      'b'.repeat(64),
      '--linux-asset',
      'Procyon_1.2.3_amd64.AppImage',
      '--output',
      caskPath,
    ],
    { cwd: repoRoot },
  );
  const cask = readFileSync(caskPath, 'utf8');
  assert.match(cask, /arch arm: "aarch64", intel: "x64"/);
  assert.match(cask, /os macos: "Procyon_1\.2\.3_#\{arch\}\.dmg"/);
  assert.match(cask, new RegExp(`sha256 arm: +"${'a'.repeat(64)}",\\s+intel: "${'c'.repeat(64)}"`));
  assert.match(read('.github', 'workflows', 'publish-homebrew.yml'), /--intel-asset/);
});

test('tags from before per-architecture bundles are refused, not half rebuilt', () => {
  const validate = workflow('release-desktop.yml').jobs.release.steps.find(
    (step) => step.name === 'Validate the release tag and its source commit',
  );
  assert.match(
    validate.run,
    /git show "\$RELEASE_COMMIT:scripts\/generate-updater-manifest\.mjs" \| grep -q macosArtifacts/u,
  );
  // The tag's own cask generator may ignore the Intel dmg; publishing that cask would break Intel.
  assert.match(
    workflowText('publish-homebrew.yml'),
    /grep -q 'intel:' generated-cask\/procyon\.rb/u,
  );
});

test('beta releases reach only the beta update channel until a human approves them', () => {
  const release = workflow('release-desktop.yml');
  assert.equal(
    release.env.RELEASE_CHANNEL,
    `\${{ github.event_name == 'workflow_dispatch' && inputs.channel || 'beta' }}`,
  );
  assert.deepEqual(release.on.workflow_dispatch.inputs.channel.options, ['beta', 'stable']);
  assert.equal(release.on.workflow_dispatch.inputs.channel.default, 'beta');
  const publish = release.jobs['updater-manifest'].steps.find(
    (step) => step.name === 'Publish update endpoints',
  );
  // The beta manifest is a superset: betas go there only, stable releases to both.
  assert.match(publish.run, /publish updater-beta\n/u);
  assert.match(
    publish.run,
    /if \[\[ "\$RELEASE_CHANNEL" == "stable" \]\]; then\n\s+publish updater-latest/u,
  );
  const create = release.jobs.release.steps.find(
    (step) => step.uses === 'softprops/action-gh-release@v3',
  );
  assert.match(create.with.prerelease, /env.RELEASE_CHANNEL == 'beta'/u);
  assert.match(create.with.name, /\(beta\)/u);
  // Neither package manager sees a beta; Chocolatey in particular has human reviewers.
  for (const job of ['homebrew', 'chocolatey']) {
    assert.match(release.jobs[job].if, /inputs\.channel == 'stable'/u);
  }
  const stable = JSON.parse(read('apps', 'fm-desktop', 'src-tauri', 'tauri.conf.json'));
  assert.match(stable.plugins.updater.endpoints[0], /updater-latest\/latest\.json$/u);
  assert.match(
    read('apps', 'fm-desktop', 'src-tauri', 'src', 'app_update.rs'),
    /updater-beta\/latest\.json/u,
  );
});

test('promoting a beta publishes its existing assets to stable without rebuilding', () => {
  const promote = workflow('promote-desktop-release.yml');
  const text = workflowText('promote-desktop-release.yml');
  assert.deepEqual(Object.keys(promote.on), ['workflow_dispatch']);
  assert.equal(promote.jobs.promote.environment, 'desktop-release');
  assert.match(promote.jobs.promote.if, /refs\/heads\/main/u);
  assert.match(text, /merge-base --is-ancestor/u);
  assert.match(text, /generate-updater-manifest\.mjs/u);
  assert.match(text, /publish updater-latest/u);
  assert.match(text, /publish updater-beta/u);
  assert.doesNotMatch(text, /build:tauri|cargo build/u);
  assert.equal(promote.jobs.homebrew.uses, './.github/workflows/publish-homebrew.yml');
  assert.equal(promote.jobs.chocolatey.uses, './.github/workflows/publish-chocolatey.yml');
  for (const job of ['homebrew', 'chocolatey']) {
    assert.equal(promote.jobs[job].needs, 'promote');
    assert.match(promote.jobs[job].if, /SEMANTIC_GEMMA_DESKTOP_EXPERIMENTAL != 'true'/u);
  }
});
