      const css=defaultCss??entry?.style_css?.[property];
      let binding=entry?.origins.bindings[property];
/*selection{*/      if(selection){
        const winner=selection.winner,candidates=entry.selections?.[property]?.candidates;
        if(!Array.isArray(candidates))throw Error('Missing declaration ranges; rebuild development sites');
        if(winner!==null&&(!Number.isInteger(winner)||winner<0||winner>=candidates.length))throw Error('Invalid winning declaration; rebuild development sites');
        if(!Array.isArray(selection.guards)||selection.guards.length!==candidates.length||(winner===null?selection.guards.some(Boolean):selection.guards[winner]!==true))throw Error('Losing declaration claimed as winner; rebuild development sites');
        delete selection.guards;
        selection.candidates=candidates;
        if(winner!==null)binding=selection.inputs[0]?.kind==='condition'?{kind:'shared',declaration:candidates[winner],applying:{...entry.site.source,file:entry.file,line:entry.position[0],col:entry.position[1],end_line:entry.position[2],end_col:entry.position[3]}}:{kind:'authored',range:candidates[winner]};
      }
/*}else{*//*}selection*/      let value=css?getComputedStyle(n).getPropertyValue(css):String(fallback);
      if(property==='text_color'&&/^rgba?\(/.test(value)){
        const [red,green,blue,alpha=1]=value.match(/[\d.]+/g).map(Number);
        value='#'+[red,green,blue,Math.round(alpha*255)].map(v=>Math.round(v).toString(16).padStart(2,'0')).join('');
      }
      const clears=(el,prop)=>{const raw=prop?el.style.getPropertyValue(prop).trim():'';return raw==='inherit'||raw==='unset'||/^var\(--exact-mode-[^,]+,\s*inherit\)$/.test(raw);};
      let own=!!(binding&&!clears(n,css)),origin=own?binding:{kind:'default',owner:'css'};
      if(!own&&inherited){
        for(let parent=n.parentElement;parent&&parent!==r;parent=parent.parentElement){
          const parentEntry=hostSites[parent.dataset.site],parentCss=defaultCss??parentEntry?.style_css?.[property];
          if(parentEntry?.origins.bindings[property]&&!clears(parent,parentCss)){
            origin={kind:'inherited',node:number(parent),property};
            return [{node:number(n),property,value,origin,...(selection?{selection}:{})},...read(parent)];
          }
        }
      }
      if(own){
        const token=entry.site.tokens.find(([p])=>p===property)?.[1],links=/*token-links{*/!Object.hasOwn(entry.origins.tokens,token)?hostSites.at(-1)?.tokens?.[token]:/*}else{*//*}token-links*/entry.origins.tokens[token];
        if(token&&links?.length)origin={kind:'token',name:token,binding,links};
      }
      return [{node:number(n),property,value,origin,...(selection?{selection}:{})}];
    };
    return read(first);
  },
  inspect(id){
    if(hostStamp===null&&!hostAdoptionAgrees)throw Error('The server children differ from the development rows; open the page first');
    const node=this.node(id),entry=node&&hostSites[node.dataset.site];
    if(!entry)throw Error('No rendered development site for '+id+'; inspect a mounted test id');
    return /*mounted-caller{*/hostMountedSite(entry,this.mounted([+node.dataset.site],[node])[0].use_id)/*}else{*/{file:entry.file,site:entry.site}/*}mounted-caller*/;
  },
  // Lookup returns emitter row keys in lexical order, without duplicate-key ordinals.
  // Scoped identities carry all enclosing [region, key] frames; legacy rows carry one.
