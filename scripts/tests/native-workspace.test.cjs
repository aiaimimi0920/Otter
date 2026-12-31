// Test the shared source/license allowlist without compiling, then verify the locked product graph.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { workspaceInputs } = require('../native-candidate/source.cjs');
const { collect } = require('../native-candidate/licenses.cjs');
const repo = path.resolve(__dirname, '../..');
const subcrates = require('../native-candidate/workspace-subcrates.json');

function localGraph() {
  const manifests = { 'otter-native': 'native/Cargo.toml', ...subcrates };
  const packages = Object.entries(manifests).map(([name, manifest]) => ({
    id: name, name, source: null, license: 'MIT', version: require('../../package.json').version,
    manifest_path: path.join(repo, manifest),
  }));
  return { packages, workspace_members: packages.map(p => p.id),
    resolve: { root: 'otter-native', nodes: packages.map(p => ({ id: p.id })) } };
}

test('the product allowlist rejects shadowed, missing and unregistered local crates', () => {
  const name = 'otter-updater';
  const manifest = 'native/otter-updater/Cargo.toml';
  assert.equal(workspaceInputs(repo, localGraph(), []).manifests.get(name), manifest);
  for (const [reason, mutate] of [
    ['missing package', m => { m.packages = m.packages.filter(p => p.name !== name); }],
    ['duplicate package', (m, p) => m.packages.push({ ...p, id: 'duplicate' })],
    ['different manifest', (_, p) => { p.manifest_path = path.join(repo, 'native/otter-core/Cargo.toml'); }],
    ['different version', (_, p) => { p.version = '0.0.0-invalid'; }],
    ['different license', (_, p) => { p.license = 'Apache-2.0'; }],
    ['registry replacement', (_, p) => { p.source = 'registry+https://invalid.example'; }],
    ['not a member', m => { m.workspace_members = m.workspace_members.filter(id => id !== name); }],
    ['not resolved', m => { m.resolve.nodes = m.resolve.nodes.filter(n => n.id !== name); }],
  ]) {
    const graph = localGraph();
    mutate(graph, graph.packages.find(p => p.name === name));
    assert.throws(() => workspaceInputs(repo, graph, []), /resolution mismatch: otter-updater/, reason);
  }
  const unknown = localGraph();
  unknown.packages.push({ name: 'otter-unregistered', source: null, version: '1.0.0' });
  assert.throws(() => workspaceInputs(repo, unknown, []), /Uninventoried local/);
});

test('locked workspace license collection rejects a substituted manifest before writing output', () => {
  const base = process.env.OTTER_NATIVE_CANDIDATE_TEST_ROOT;
  assert.ok(base && path.isAbsolute(base), 'Set absolute OTTER_NATIVE_CANDIDATE_TEST_ROOT');
  fs.mkdirSync(base, { recursive: true });
  const metadataPath = process.env.OTTER_NATIVE_LICENSE_METADATA;
  assert.ok(metadataPath, 'Set OTTER_NATIVE_LICENSE_METADATA to locked Cargo metadata');
  const metadata = JSON.parse(fs.readFileSync(metadataPath, 'utf8'));
  const registry = path.join(process.env.CARGO_HOME || path.join(process.env.USERPROFILE, '.cargo'), 'registry/src');
  const parent = fs.mkdtempSync(path.join(base, 'workspace-license-'));
  const rejected = path.join(parent, 'rejected');
  metadata.packages.find(p => p.name === 'otter-updater').manifest_path = path.join(repo, 'native/Cargo.toml');
  assert.throws(() => collect(repo, metadata, rejected, registry), /resolution mismatch: otter-updater/);
  assert.equal(fs.existsSync(rejected), false);
});
