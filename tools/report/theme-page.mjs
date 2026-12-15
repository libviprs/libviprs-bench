export const themeBoot = String.raw`(function(){try{var t=localStorage.getItem('report-theme');if(t==='dark'||t==='light'){document.documentElement.setAttribute('data-theme',t);}}catch(e){}})();`;

export const themeSwitch = String.raw`(function(){
var root=document.documentElement,button=document.getElementById('report-theme');
function effective(){
var t=root.getAttribute('data-theme');
if(t){return t;}
return window.matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light';
}
function label(){button.textContent='Theme: '+effective();}
button.addEventListener('click',function(){
var next=effective()==='dark'?'light':'dark';
root.setAttribute('data-theme',next);
try{localStorage.setItem('report-theme',next);}catch(e){}
label();
});
label();
})();`;
