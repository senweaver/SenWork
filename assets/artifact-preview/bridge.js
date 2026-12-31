(function(){
  if(window.__senPreviewBridge)return;
  window.__senPreviewBridge=true;
  var nativeOpen=window.open;
  var own=Object.prototype.hasOwnProperty;
  function memoryStorage(){
    var data={};
    return {
      getItem:function(k){k=String(k);return own.call(data,k)?data[k]:null;},
      setItem:function(k,v){data[String(k)]=String(v);},
      removeItem:function(k){delete data[String(k)];},
      clear:function(){data={};},
      key:function(i){var keys=Object.keys(data);return i<keys.length?keys[i]:null;},
      get length(){return Object.keys(data).length;}
    };
  }
  ['localStorage','sessionStorage'].forEach(function(name){
    var usable=false;
    try{var store=window[name];var probe='__sen_probe__';store.setItem(probe,'1');store.removeItem(probe);usable=true;}catch(err){usable=false;}
    if(!usable){try{Object.defineProperty(window,name,{configurable:true,value:memoryStorage()});}catch(err){}}
  });
  try{void document.cookie;}catch(err){
    try{var jar='';Object.defineProperty(document,'cookie',{configurable:true,get:function(){return jar;},set:function(v){jar=String(v).split(';')[0];}});}catch(inner){}
  }
  function send(message){message.__senPreview=1;try{parent.postMessage(message,'*');}catch(err){}}
  function isExternal(href){return /^(https?:|mailto:|tel:)/i.test(href);}
  function sameOrigin(link){return link.protocol===location.protocol&&link.host===location.host;}
  document.addEventListener('click',function(e){
    if(e.defaultPrevented)return;
    var node=e.target;
    var anchor=node&&node.closest?node.closest('a[href]'):null;
    if(!anchor)return;
    var href=anchor.href||'';
    if(!isExternal(href))return;
    if(sameOrigin(anchor)){
      var frame=anchor.getAttribute('target');
      if(frame&&frame!=='_self'){e.preventDefault();location.href=href;}
      return;
    }
    e.preventDefault();
    send({t:'preview:open-external',href:href});
  },false);
  window.open=function(url){
    var probe=document.createElement('a');
    probe.href=url===undefined||url===null?'':String(url);
    if(isExternal(probe.href)&&!sameOrigin(probe)){send({t:'preview:open-external',href:probe.href});return null;}
    return nativeOpen.apply(window,arguments);
  };
  window.addEventListener('keydown',function(e){if(e.key==='Escape'&&!e.defaultPrevented)send({t:'preview:escape'});},false);
  function measure(){
    var de=document.documentElement;var b=document.body;
    return {w:Math.max(de?de.scrollWidth:0,b?b.scrollWidth:0),h:Math.max(de?de.scrollHeight:0,b?b.scrollHeight:0)};
  }
  function postSize(){var size=measure();if(size.w>0&&size.h>0)send({t:'preview:size',w:size.w,h:size.h,vw:window.innerWidth,vh:window.innerHeight});}
  function postTitle(){
    var title=(document.title||'').replace(/\s+/g,' ').trim();
    if(!title){var heading=document.querySelector('h1');title=heading?(heading.textContent||'').replace(/\s+/g,' ').trim():'';}
    if(title)send({t:'preview:title',title:title.slice(0,200)});
  }
  window.addEventListener('message',function(e){
    if(e.source!==parent)return;
    var d=e.data||{};if(!d.__senPreview)return;
    if(d.t==='preview:measure'){postSize();}
  });
  document.addEventListener('DOMContentLoaded',function(){send({t:'preview:ready'});postTitle();postSize();});
  window.addEventListener('load',function(){postTitle();postSize();window.setTimeout(postSize,200);});
  window.addEventListener('resize',postSize);
  send({t:'preview:ready'});
})();
