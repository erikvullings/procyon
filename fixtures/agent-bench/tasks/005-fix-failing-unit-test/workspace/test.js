const assert=require('assert');const {slug}=require('./slug');
assert.strictEqual(slug('Hello World'),'hello-world');
assert.strictEqual(slug('  Many   Spaces  '),'many-spaces');
console.log('ok');
