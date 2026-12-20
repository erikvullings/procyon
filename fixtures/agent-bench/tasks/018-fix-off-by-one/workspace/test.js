const assert=require('assert');const {paginate}=require('./paginate');
const xs=[1,2,3,4,5];
assert.deepStrictEqual(paginate(xs,1,2),[1,2]);
assert.deepStrictEqual(paginate(xs,2,2),[3,4]);
assert.deepStrictEqual(paginate(xs,3,2),[5]);
console.log('ok');
