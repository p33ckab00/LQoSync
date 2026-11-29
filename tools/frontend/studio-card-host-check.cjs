// Isolated fixture only: world-space editing, gesture guards, zoom, and focus.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});
  const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-card-host';fs.mkdirSync(out,{recursive:true});
  let page;
  try{
    page=await browser.newPage({viewport:{width:1440,height:1000},hasTouch:true});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto('http://127.0.0.1:19581');
    await page.getByLabel('Username',{exact:true}).fill('browser-test');
    await page.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);
    await page.getByRole('button',{name:'Sign in',exact:true}).click();
    await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
    const north=page.locator('.sankey-card[data-node-id="tm-node-wan-north"]');
    const host=page.locator('.canvas-inline-card');
    const layer=page.locator('.canvas-layer');
    const transform=()=>layer.evaluate(e=>e.style.transform);
    // The cog opens the card editor (owner, 2026-11-29); by keyboard: the card, Tab, Enter.
    const open=async()=>{await north.focus();await page.keyboard.press('Tab');await page.keyboard.press('Enter');await host.waitFor({timeout:5000});};
    await north.waitFor();await page.waitForTimeout(100);
    const originalCamera=await transform();
    await open();
    assert.equal(await host.evaluate(e=>e.parentElement.classList.contains('canvas-layer')),true,'host is in world space');
    assert.equal(await page.locator('dialog[open]').count(),0,'node editing opens no modal');
    const field=host.locator('input').first();
    assert.equal(await field.evaluate(e=>e===document.activeElement),true,'first field receives focus');
    await page.locator('.sankey-minimap-editor').waitFor();
    const before=await transform();
    const b=await field.boundingBox();
    await page.mouse.move(b.x+12,b.y+b.height/2);await page.mouse.down();
    await page.mouse.move(b.x+80,b.y+b.height/2,{steps:4});await page.mouse.up();
    await field.press('ArrowLeft');await field.press('-');
    await field.evaluate(e=>{e.dispatchEvent(new WheelEvent('wheel',{deltaY:240,bubbles:true,cancelable:true}));});
    await host.locator('.canvas-inline-body').evaluate(e=>e.dispatchEvent(new WheelEvent('wheel',{deltaY:100,bubbles:true,cancelable:true})));
    await field.pressSequentially(' draft');
    await host.evaluate(e=>{
      const editable=document.createElement('div');editable.contentEditable='true';
      const child=document.createElement('span');child.textContent='Edit text';editable.append(child);e.append(editable);
      child.dispatchEvent(new WheelEvent('wheel',{deltaY:100,bubbles:true,cancelable:true}));
      editable.focus();child.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',bubbles:true,cancelable:true}));editable.remove();
    });
    assert.equal(await transform(),before,'typing and wheel events do not move the camera');
    await host.getByRole('button',{name:'Close card',exact:true}).focus();await page.keyboard.press('Tab');
    assert.equal(await field.evaluate(e=>e===document.activeElement),true,'Tab stays in the editor');
    const draftValue=await field.inputValue();
    // Collapse at the zoom threshold; camera controls remain reachable by pointer.
    for(let i=0;i<5;i++)await page.getByRole('button',{name:'Zoom out',exact:true}).click();
    await host.getByRole('button',{name:'Zoom to edit',exact:true}).waitFor();
    assert.equal(await host.locator('input').count(),0,'fields are unmounted below 60 percent');
    await host.getByRole('button',{name:'Zoom to edit',exact:true}).click();
    assert.equal(await field.inputValue(),draftValue,'zoom preserves the form draft');
    await page.keyboard.press('Escape');await host.waitFor({state:'hidden'});
    // The cog opened the editor: Escape returns the focus to that cog (owner, 2026-11-29).
    await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='Configure WAN North');
    assert.equal(await transform(),originalCamera,'closing restores the original camera');
    for(const width of [1440,768,390]){
      await page.setViewportSize({width,height:1000});await open();
      const b=await host.boundingBox(),v=await page.locator('.canvas-viewport').boundingBox();
      assert.ok(b.x>=v.x&&b.x+b.width<=v.x+v.width+1,'expanded card fits the viewport');
      assert.equal(await host.evaluate(e=>e.scrollWidth<=e.clientWidth+1),true,'card has no horizontal overflow');
      assert.ok(await host.getByRole('button',{name:'Close card',exact:true}).evaluate(e=>{const r=e.getBoundingClientRect();return document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)?.closest('button')===e;}),'floating tools do not cover Close');
      for(const colorScheme of ['light','dark']){
        await page.emulateMedia({colorScheme});
        await page.screenshot({path:`${out}/card-host-${width}-${colorScheme}.png`});
      }
      await page.keyboard.press('Escape');
    }
    await page.setViewportSize({width:1440,height:1000});await open();await page.setViewportSize({width:390,height:1000});
    await page.waitForTimeout(100);
    const resized=await host.boundingBox(),view=await page.locator('.canvas-viewport').boundingBox();
    assert.ok(resized.x>=view.x&&resized.x+resized.width<=view.x+view.width+1,'an open card fits after resize');
    await page.keyboard.press('Escape');
    await page.setViewportSize({width:667,height:375});await open();
    assert.ok((await host.boundingBox()).height>=120,'a short viewport keeps usable editor space');
    assert.ok(await field.evaluate(e=>{const r=e.getBoundingClientRect();return document.elementFromPoint(r.x+8,r.y+r.height/2)?.closest('input')===e;}),'short-screen controls do not cover a field');
    await page.screenshot({path:`${out}/card-host-landscape.png`});
    const body=host.locator('.canvas-inline-body'),bb=await body.boundingBox();
    assert.ok(await body.evaluate(e=>e.scrollHeight>e.clientHeight),'short card body scrolls');
    const camera=await transform(),cdp=await page.context().newCDPSession(page);
    const x=bb.x+bb.width/2,y=bb.y+bb.height-3;
    await cdp.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x,y}]});
    for(let i=1;i<=5;i++){
      await cdp.send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[{x,y:y-i*(bb.height-6)/5}]});
      await page.waitForTimeout(30);
    }
    await cdp.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
    await page.waitForFunction(()=>document.querySelector('.canvas-inline-body').scrollTop>0);
    assert.equal(await transform(),camera,'touch scroll does not pan the camera');
    await page.keyboard.press('Escape');
    assert.deepEqual(errors,[],'no browser errors');
    console.log('PASS: world-space card, input guards, zoom threshold, focus, and narrow widths');
  }catch(e){if(page)await page.screenshot({path:`${out}/card-host-failure.png`});throw e;}finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});
