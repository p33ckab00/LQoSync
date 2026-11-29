// Isolated fixture: a pinned WAN becomes a WAN node from its own card; unpin of a saved WAN asks first.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');const assert=require('node:assert/strict'),fs=require('node:fs');
(async()=>{const b=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-wan-card';fs.mkdirSync(out,{recursive:true});let p;
try{
 p=await b.newPage({viewport:{width:1440,height:1000}});const errors=[],edits=[],reads=[],decisions=new Map([['pppoe-out3','pin']]);let revision=42,created=null;const ops=new Map();
 const router='lq3-00000000000000a1';
 p.on('pageerror',e=>errors.push(e.message));
 const saved=key=>{revision++;const op={key,state:'saved',receipt:{key,state:'saved',base_revision:String(revision-1),revision:String(revision),error:null}};ops.set(key,op);return op;};
 await p.route('**/api/v1/topology',async r=>{const resp=await r.fetch(),j=await resp.json();j.registry_revision=String(revision);
   if(created){j.sources.push({id:'wan-new',name:'pppoe-out3',kind:'wan',router_id:router,endpoint:'pppoe-out3'});
     j.nodes.push({id:'tm-node-wan-new',name:created.name,parent:null,kind:'wan',source_id:'wan-new',capacity:{mode:'fixed',down_mbps:created.down_mbps,up_mbps:created.up_mbps,factor_percent:created.factor_percent},alias:false,calculated_mbps:[created.down_mbps,created.up_mbps],exported_mbps:null,members:0},
       {id:'tm-node-new-child',name:'Fiber group',parent:'tm-node-wan-new',kind:'group',source_id:null,capacity:{mode:'automatic'},alias:false,members:0});}
   await r.fulfill({response:resp,json:j});});
 await p.route('**/api/v1/routers/*/source-config',async r=>{const resp=await r.fetch();if(!resp.ok()){await r.fulfill({response:resp});return;}const c=await resp.json(),w=c.wan_candidates[0];c.policy_revision=String(revision);c.wan_candidates=['pppoe-out3','pppoe-out4'].map(interface=>({...w,interface,decision:decisions.get(interface)||null}));await r.fulfill({response:resp,json:c});});
 await p.route('**/api/v1/topology/reads',async r=>{const q=r.request().postDataJSON();reads.push(q);const op={key:q.key,state:'done',receipt:null,discovery:{collected_at:1,routers:[{router_id:router,name:'Access-01',state:'ok',error:null,candidates:[{name:'pppoe-out3',kind:'pppoe-out',running:true,disabled:false,suggested:true,used_by:[],default_route:true}]}],sources:[]}};ops.set(q.key,op);await r.fulfill({json:op});});
 await p.route('**/api/v1/topology/edits',async r=>{const q=r.request().postDataJSON();edits.push(q);
   if(q.edit.kind==='wan.create'){assert.equal(reads.length,1,'the WAN read runs before wan.create');created=q.edit;}
   else if(q.edit.kind==='wan.candidate_set'){decisions.set(q.edit.interface,q.edit.decision==='clear'?null:q.edit.decision);}
   else if(!['node.update','card.capacity'].includes(q.edit.kind)){await r.fallback();return;}
   await r.fulfill({json:saved(q.key)});});
 await p.route('**/api/v1/topology/operations/**',async r=>{const known=ops.get(r.request().url().split('/').pop());if(known){await r.fulfill({json:known});return;}await r.fallback();});
 await p.goto('http://127.0.0.1:19581');await p.getByLabel('Username',{exact:true}).fill('browser-test');await p.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);await p.getByRole('button',{name:'Sign in',exact:true}).click();await p.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
 // The pin comes from the cached evidence of the router card.
 const card=p.locator('.canvas-inline-card');await p.getByRole('button',{name:'Configure Access-01',exact:true}).click();await card.getByRole('button',{name:'Sources',exact:true}).click();await card.locator('.studio-wan-row[data-interface="pppoe-out3"]').getByText('Pinned',{exact:true}).waitFor();await p.keyboard.press('Escape');await card.waitFor({state:'detached'});
 const draft=p.locator('.canvas-draft-wan').filter({hasText:'pppoe-out3'});await draft.waitFor();
 await draft.getByRole('button',{name:'WAN settings for pppoe-out3',exact:true}).click();await card.waitFor();
 assert.equal(await p.locator('dialog[open]').count(),0,'the WAN card opens no modal');
 assert.equal(await card.getByLabel('Name',{exact:true}).evaluate(e=>e===document.activeElement),true,'focus moves to the first field');
 const name=card.getByLabel('Name',{exact:true});await name.fill('');await name.pressSequentially('Fiber 1');assert.equal(await name.evaluate(e=>e===document.activeElement),true,'typing keeps focus');
 await card.getByRole('button',{name:'Add WAN',exact:true}).click();await card.getByText('Enter download and upload as whole Mbps above 0.',{exact:true}).waitFor();assert.equal(edits.length+reads.length,0,'an invalid card sends nothing');
 await card.getByLabel('Download Mbps',{exact:true}).fill('500');await card.getByLabel('Upload Mbps',{exact:true}).fill('100');
 await card.getByLabel('Download factor %',{exact:true}).fill('90');await card.getByRole('button',{name:'Add WAN',exact:true}).click();await card.getByText(/Enter both factors/).waitFor();
 await card.getByLabel('Upload factor %',{exact:true}).fill('80');assert.equal(await card.getByText(/Enter both factors/).count(),0,'an edit clears the old error');await p.screenshot({path:`${out}/wan-card-draft.png`});
 for(const width of [390,1440]){await p.setViewportSize({width,height:1000});assert.ok(await card.locator('.canvas-inline-body').evaluate(e=>e.scrollWidth<=e.clientWidth+1),'no sideways scroll');if(width===390){await p.emulateMedia({colorScheme:'dark'});await p.screenshot({path:`${out}/wan-card-draft-390-dark.png`});await p.emulateMedia({colorScheme:'light'});}}
 await card.getByRole('button',{name:'Add WAN',exact:true}).click();await card.waitFor({state:'detached'});
 const solid=p.locator('.sankey-card[data-node-id="tm-node-wan-new"]');await solid.waitFor();assert.equal(await draft.count(),0,'the solid WAN card replaces the draft');
 assert.deepEqual(reads[0].routers,[router]);assert.equal(reads[0].job,'wan');
 assert.deepEqual(created,{kind:'wan.create',router_id:router,endpoint_ref:'pppoe-out3',name:'Fiber 1',down_mbps:500,up_mbps:100,factor_percent:[90,80]});
 await p.screenshot({path:`${out}/wan-card-solid.png`});
 // A capacity edit of the saved WAN uses the current node edit.
 await solid.locator('xpath=following-sibling::button[contains(@class,"canvas-card-cog")][1]').click();await card.waitFor();const down=card.getByLabel('Download',{exact:true});await down.fill('600');await down.press('Tab');
 for(let i=0;i<50&&!edits.some(e=>['node.update','card.capacity'].includes(e.edit.kind));i++)await p.waitForTimeout(100);
 const cap=edits.find(e=>['node.update','card.capacity'].includes(e.edit.kind));assert.ok(cap,'the capacity edit is sent');assert.equal(cap.edit.capacity.down_mbps,600);
 await p.keyboard.press('Escape');await card.waitFor({state:'detached'});
 // Unpin of a saved WAN with children asks first and names the count.
 await p.getByRole('button',{name:'Configure Access-01',exact:true}).click();await card.getByRole('button',{name:'Sources',exact:true}).click();
 const before=edits.length;await card.getByRole('button',{name:'Unpin pppoe-out3',exact:true}).click();
 const ask=card.locator('.studio-wan-confirm');await ask.getByText(/1 card below it/).waitFor();assert.equal(edits.length,before,'the first click sends nothing');
 await ask.scrollIntoViewIfNeeded();await p.screenshot({path:`${out}/wan-card-unpin-confirm.png`});
 await ask.getByRole('button',{name:'Keep pin',exact:true}).click();await ask.waitFor({state:'detached'});assert.equal(edits.length,before);
 await card.getByRole('button',{name:'Unpin pppoe-out3',exact:true}).click();await ask.getByRole('button',{name:'Unpin',exact:true}).click();
 await card.getByRole('button',{name:'Pin pppoe-out3',exact:true}).waitFor();const clear=edits.at(-1);assert.equal(clear.edit.kind,'wan.candidate_set');assert.equal(clear.edit.decision,'clear');
 assert.equal(await solid.count(),1,'unpin keeps the WAN node');
 // A pin without a node unpins at once.
 await card.getByRole('button',{name:'Pin pppoe-out4',exact:true}).click();await card.getByRole('button',{name:'Unpin pppoe-out4',exact:true}).click();await card.getByRole('button',{name:'Pin pppoe-out4',exact:true}).waitFor();assert.equal(await card.locator('.studio-wan-confirm').count(),0);
 assert.deepEqual(errors,[]);console.log('PASS: draft WAN card saves wan.create after a WAN read, solid card replaces it, capacity edit, unpin asks with the child count');
}catch(e){if(p)await p.screenshot({path:`${out}/wan-card-failure.png`});throw e;}finally{await b.close();}})().catch(e=>{console.error(e);process.exit(1)});
