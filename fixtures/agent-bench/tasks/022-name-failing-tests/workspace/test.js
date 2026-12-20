const tests={
  'adds numbers':()=>{if(1+1!==2)throw new Error('x')},
  'parses dates':()=>{throw new Error('bad date')},
  'trims text':()=>{if(' a '.trim()!=='a')throw new Error('x')},
  'sorts words':()=>{throw new Error('bad order')},
};
let failed=0;
for(const [n,t] of Object.entries(tests)){try{t();console.log('PASS',n)}catch(e){failed++;console.log('FAIL',n,'-',e.message)}}
process.exit(failed?1:0);
