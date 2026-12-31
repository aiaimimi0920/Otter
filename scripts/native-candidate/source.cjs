// Source identity for independent native candidates; no credential-content reads or claims of reproducible/signed builds.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { verifiedSources, verifyResolution, checkedPath } = require('../release/third-party-sources.cjs');
const design = require('./design-source.cjs');
const rxing = require('./rxing-source.cjs');
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const encoded = value => JSON.stringify(value);

function filesUnder(root, relative, output) {
  const directory = checkedPath(root, relative);
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const name = `${relative}/${entry.name}`;
    if (entry.isSymbolicLink()) throw new Error(`Linked native build input: ${name}`);
    if (entry.isDirectory()) filesUnder(root, name, output);
    else if (entry.isFile()) output.add(name);
    else throw new Error(`Unsupported native build input: ${name}`);
  }
}

// An unreviewed Cargo path dependency must never gain the product's sources or MIT license.
// Keep the host separate: recursively scanning native/ would include Cargo's target directories.
function workspaceInputs(root, metadata, identities) {
  const subcrates = JSON.parse(fs.readFileSync(checkedPath(root, 'scripts/native-candidate/workspace-subcrates.json'), 'utf8'));
  const manifests = new Map([['otter-native', 'native/Cargo.toml']]);
  for (const [name, relative] of Object.entries(subcrates)) {
    if (!/^otter-[a-z0-9-]+$/.test(name) || manifests.has(name) ||
        !/^native\/[a-z0-9-]+\/Cargo\.toml$/.test(relative) || [...manifests.values()].includes(relative)) {
      throw new Error(`Invalid native subcrate mapping: ${name}`);
    }
    manifests.set(name, relative);
  }
  if (metadata.packages.some(p => p.source == null && !manifests.has(p.name) &&
      !identities.some(entry => entry.name === p.name && entry.version === p.version))) {
    throw new Error('Uninventoried local Cargo dependency');
  }
  const { version } = JSON.parse(fs.readFileSync(checkedPath(root, 'package.json'), 'utf8'));
  for (const [name, relative] of manifests) {
    const matches = metadata.packages.filter(p => p.name === name);
    const pkg = matches[0];
    const expected = checkedPath(root, relative);
    if (matches.length !== 1 || pkg.source !== null || pkg.version !== version || pkg.license !== 'MIT' ||
        !metadata.workspace_members.includes(pkg.id) || !metadata.resolve.nodes.some(n => n.id === pkg.id) ||
        !path.isAbsolute(pkg.manifest_path) || path.relative(expected, pkg.manifest_path) !== '' ||
        fs.realpathSync(pkg.manifest_path) !== fs.realpathSync(expected)) {
      throw new Error(`Native package resolution mismatch: ${name}`);
    }
  }
  return { version, manifests };
}

function snapshot(root, metadata, channel = 'internal') {
  if (!['internal', 'public'].includes(channel)) throw new Error('Invalid build channel');
  root = fs.realpathSync(root);
  const identities = verifiedSources(root);
  verifyResolution(root, identities, metadata);
  const workspace = workspaceInputs(root, metadata, identities);
  const designFiles = design.sourceFiles(root, metadata);
  const rxingFiles = rxing.sourceFiles(root, metadata);
  if (metadata.packages.some(p => p.source?.startsWith('git+') && ![design.NAME, rxing.NAME].includes(p.name))) {
    throw new Error('Uninventoried Git Cargo dependency');
  }
  const version = JSON.parse(fs.readFileSync(checkedPath(root, 'version-state.json'), 'utf8'));
  if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version.publicVersion) || version.publicVersion !== workspace.version ||
      !Number.isInteger(version.internalRevision) ||
      version.internalRevision < 0 || version.internalRevision > 65535 ||
      (channel === 'public' && version.internalRevision !== 0)) throw new Error('Invalid native build version');
  const names = new Set(['native/Cargo.toml', 'native/Cargo.lock', 'native/build.rs', 'native/windows.manifest',
    'package.json', 'version-state.json', 'third_party/sources.json',
    'scripts/build-native-candidate.ps1', 'scripts/package-native-candidate.ps1', 'scripts/verify-native-package.ps1',
    'scripts/version-identity.ps1', 'scripts/file-hash.ps1', 'THIRD_PARTY_NOTICES.md',
    'scripts/release/PathSafety.ps1', 'scripts/release/third-party-sources.cjs']);
  for (const [name, manifest] of workspace.manifests) {
    if (name !== 'otter-native') filesUnder(root, path.posix.dirname(manifest), names);
  }
  for (const directory of ['native/src', 'native/assets', 'native/tests', 'native/build_support', 'scripts/native-candidate']) {
    filesUnder(root, directory, names);
  }
  for (const directory of ['.cargo', 'native/.cargo']) {
    if (fs.existsSync(path.join(root, directory))) filesUnder(root, directory, names);
  }
  for (const name of ['rust-toolchain', 'rust-toolchain.toml', 'native/rust-toolchain', 'native/rust-toolchain.toml']) {
    if (fs.existsSync(path.join(root, name))) names.add(name);
  }
  for (const entry of identities) {
    names.add(entry.manifest);
    names.add(entry.patch);
    filesUnder(root, entry.directory, names);
  }
  const files = [...names].sort().map(name => {
    const bytes = fs.readFileSync(checkedPath(root, name));
    return { path: name, bytes: bytes.length, sha256: hash(bytes) };
  });
  files.push(...designFiles, ...rxingFiles);
  files.sort((a, b) => a.path < b.path ? -1 : a.path > b.path ? 1 : 0);
  return { schemaVersion: 1, kind: 'otter-native-build-inputs',
    buildVersion: channel === 'public' ? `v${version.publicVersion}` : `v${version.publicVersion}.${version.internalRevision}`, productVersion: version.publicVersion,
    internalRevision: version.internalRevision, identities, files, sourceSha256: hash(encoded(files)) };
}

function assertUnchanged(before, after) {
  if (encoded(before) !== encoded(after)) throw new Error('Native build inputs changed during build; candidate rejected');
}

if (require.main === module) {
  const [root, metadataFile, output, channel] = process.argv.slice(2);
  const result = snapshot(root, JSON.parse(fs.readFileSync(metadataFile, 'utf8')), channel);
  fs.writeFileSync(output, JSON.stringify(result, null, 2) + '\n', { encoding: 'utf8', flag: 'wx' });
}
module.exports = { snapshot, assertUnchanged, hash, workspaceInputs };
