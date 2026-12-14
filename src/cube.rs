//! Readout provider for the public Chaos Core Cube host extension.

use core::{ffi::c_void, mem, ptr};

use crate::{cpu_tenths,memory_kib,storage_kib};
use chaos_sdk::cube::{HomeCard,HomeCardValue,ReadResource,HomeHostApi as ResourceHost};

#[cfg(not(feature = "manual-home"))]
#[repr(C)]
struct Descriptor {
    size: u32,
    magic: u32,
    abi: u32,
    id: &'static u8,
    page_count: u32,
    activate: unsafe extern "C" fn(*const c_void) -> i32,
    deactivate: extern "C" fn() -> i32,
    title: Option<unsafe extern "C" fn(u32) -> *const u8>,
    render: Option<unsafe extern "C" fn(u32, *const c_void) -> i32>,
    event: Option<unsafe extern "C" fn(u32, u32) -> i32>,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    #[cfg(not(feature = "manual-home"))]
    assert!(mem::size_of::<Descriptor>() == 40);
    assert!(mem::size_of::<ResourceHost>() == 28);
};

#[cfg(not(feature = "manual-home"))]
#[used]
#[no_mangle]
static cube_plugin: Descriptor = Descriptor {
    size: mem::size_of::<Descriptor>() as u32,
    magic: u32::from_le_bytes(*b"CBA1"),
    abi: 1,
    id: &b"resource_monitor\0"[0],
    page_count: chaos_sdk::cube::HOME_CARDS_FLAG,
    activate,
    deactivate,
    title: None,
    render: None,
    event: None,
};

pub unsafe extern "C" fn activate(host: *const c_void) -> i32 {
    let header = host.cast::<[u32; 2]>();
    if header.is_null() || !header.is_aligned() {
        return -22;
    }
    let [size, abi] = header.read();
    if abi != 1 || size < mem::size_of::<ResourceHost>() as u32 {
        return -71;
    }
    let host = &*host.cast::<ResourceHost>();
    let Some(register)=host.register_home_cards else{return -71;};
    register(host.owner,CARDS.as_ptr(),CARDS.len() as u32)
}
pub extern "C" fn deactivate()->i32 {0}

const fn card(key:u32,title:&[u8],progress:bool)->HomeCard {
    let mut text=[0;64];let mut i=0;
    while i<title.len() {text[i]=title[i];i+=1;}
    HomeCard {size:mem::size_of::<HomeCard>() as u32,key,title:text,progress:progress as u32,refresh:Some(refresh)}
}
// Business titles, order and visual choice are registered by this submodule.
static CARDS:[HomeCard;3]=[
    card(1,"CPU占用".as_bytes(),false),
    card(2,"内存占用".as_bytes(),true),
    card(3,"存储占用".as_bytes(),true),
];
unsafe extern "C" fn refresh(key:u32,read:ReadResource,out:*mut HomeCardValue)->i32 {
    if out.is_null() || !out.is_aligned() {return -22;}
    let mut value=HomeCardValue::EMPTY;
    value.text[..3].copy_from_slice(b"--\0");
    let mut input=[0;1024];
    let count=read(key,input.as_mut_ptr(),input.len() as u32);
    if count>0 && (count as usize)<input.len() {
        let data=&input[..count as usize];
        if key==1 {
            if let Some(cpu)=cpu_tenths(data) {
                let n=number(&mut value.text,cpu/10);
                value.text[n]=b'.';value.text[n+1]=b'0'+(cpu%10) as u8;value.text[n+2]=b'%';value.text[n+3]=0;
            }
        }else {
            let usage=match key {2=>memory_kib(data),3=>storage_kib(data),_=>None};
            if let Some((used,total))=usage {
                let n=amount(&mut value.text,used);value.text[n]=b'/';
                let end=n+1+amount(&mut value.text[n+1..],total);value.text[end]=0;
                value.percent=percent(used,total);
            }
        }
    }
    ptr::write(out,value);0
}
fn number(out:&mut [u8],mut value:u32)->usize {
    let mut digits=[0;10];let mut n=0;
    loop {digits[n]=b'0'+(value%10) as u8;n+=1;value/=10;if value==0 {break;}}
    for i in 0..n {out[i]=digits[n-i-1];}n
}
fn amount(out:&mut [u8],kib:u32)->usize {
    if kib<1024 {let n=number(out,kib);out[n]=b'K';n+1}
    else {let n=number(out,kib/1024);out[n]=b'.';out[n+1]=b'0'+((kib%1024)*10/1024) as u8;out[n+2]=b'M';n+3}
}
fn percent(used:u32,total:u32)->i32 {
    if total==0 || used>total {return -1;}
    let mut remain=0;let mut result=0;
    for _ in 0..100 {
        if remain>=total-used {remain-=total-used;result+=1;}else{remain+=used;}
    }
    result
}

#[cfg(all(target_os = "none", not(feature = "manual-home")))]
#[panic_handler]
fn panic(_info:&core::panic::PanicInfo)->! {loop {core::hint::spin_loop();}}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use self::std::{sync::Mutex,vec::Vec};
    static REGISTERED:Mutex<Vec<HomeCard>>=Mutex::new(Vec::new());
    unsafe extern "C" fn register(owner:u32,cards:*const HomeCard,count:u32)->i32 {
        assert_eq!(owner,7);
        *REGISTERED.lock().unwrap()=core::slice::from_raw_parts(cards,count as usize).to_vec();0
    }
    extern "C" fn open(_:u32,_:u32)->i32 {0}
    extern "C" fn redraw(_:u32) {}
    unsafe extern "C" fn read(key:u32,out:*mut u8,capacity:u32)->i32 {
        let text:&[u8]=match key {1=>b"67.5%\n",2=>b"Umem: 16384 2048 14336 1024 2 1\n",
            3=>b"littlefs 128M 48M 80M /data\n",_=>return -22};
        assert!(text.len()<capacity as usize);ptr::copy_nonoverlapping(text.as_ptr(),out,text.len());text.len() as i32
    }
    unsafe extern "C" fn unavailable(_:u32,_:*mut u8,_:u32)->i32 {-5}
    #[test]
    fn module_registers_its_own_cards_and_formats_live_or_missing_values() {unsafe {
        let mut host=ResourceHost {size:mem::size_of::<ResourceHost>() as u32,abi:1,owner:7,
            open_page:open,redraw,register_resource_sampler:None,register_home_cards:Some(register)};
        assert_eq!(activate((&host as *const ResourceHost).cast()),0);
        let cards=REGISTERED.lock().unwrap();
        assert_eq!(cards.len(),3);
        for (index,expected) in ["CPU占用","内存占用","存储占用"].iter().enumerate() {
            let card=cards[index];assert!(card.title.starts_with(expected.as_bytes()));
            assert_eq!(card.progress,if index==0 {0}else{1});
            let callback=card.refresh.unwrap();let mut value=HomeCardValue::EMPTY;
            assert_eq!(callback(card.key,read,&mut value),0);
            let text=[b"67.5%\0".as_slice(),b"2K/16K\0",b"48.0M/128.0M\0"][index];
            assert!(value.text.starts_with(text));assert_eq!(value.percent,[-1,12,37][index]);
            assert_eq!(callback(card.key,unavailable,&mut value),0);
            assert!(value.text.starts_with(b"--\0") && value.percent==-1);
        }
        host.size=20;assert_eq!(activate((&host as *const ResourceHost).cast()),-71);
        assert_eq!(percent(u32::MAX-1,u32::MAX),99);assert_eq!(percent(1,0),-1);
    }}
}
