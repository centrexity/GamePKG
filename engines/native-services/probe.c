/* Asset-free native caller. Game-facing code uses only the GamePKG ABI. */
#include "gamepkg_port.h"
_Static_assert(sizeof(uint64_t)==8,"64-bit IDs");
_Static_assert(sizeof(uint32_t)==4,"32-bit wire fields");
_Static_assert(GAMEPKG_SIMD_ABI==2u,"SIMD helper ABI");
_Static_assert(GAMEPKG_PORT_J3D_MATERIAL_IDENTITY_V2==177u,"op 177");
_Static_assert(GAMEPKG_PORT_FONT_ATLAS_RELEASE==198u,"op 198");
_Static_assert(GAMEPKG_PORT_J3D_STATE_V2_BYTES==904u,"v2 state bytes");
_Static_assert(GAMEPKG_PORT_J3D_VERTEX_V2_BYTES==44u,"v2 vertex bytes");
_Static_assert(GAMEPKG_PORT_CALLBACK_EVENT_BYTES==40u,"callback record bytes");
_Static_assert(GAMEPKG_PORT_PCM_HEADER_BYTES==28u,"PCM header bytes");
_Static_assert(GAMEPKG_PORT_THP_CHUNK_HEADER_BYTES==44u,"THP chunk header bytes");
_Static_assert(GAMEPKG_PORT_THP_STATUS_BYTES==48u,"THP status bytes");
_Static_assert(GAMEPKG_PORT_FONT_GLYPH_RECORD_BYTES==32u,"font glyph record bytes");
_Static_assert(GAMEPKG_PORT_FONT_KERN_RECORD_BYTES==12u,"font kern record bytes");
#define CHECK(x) do { if (!(x)) return __LINE__; } while(0)
int port_client_probe(uint64_t rom) {
    uint8_t reply[64]={0},request[32]={0};
    uint32_t simd_a[4]={1,2,3,4},simd_b[4]={10,20,30,40},simd_out[4]={0};
    float float_a[4]={1.0f,2.0f,3.0f,4.0f},float_b[4]={10.0f,20.0f,30.0f,40.0f},float_out[4]={0};
    gamepkg_simd_u32x4_add(simd_a,simd_b,simd_out);
    CHECK(simd_out[0]==11 && simd_out[1]==22 && simd_out[2]==33 && simd_out[3]==44);
    gamepkg_simd_f32x4_add(float_a,float_b,float_out);
    CHECK(float_out[0]==11.0f && float_out[1]==22.0f && float_out[2]==33.0f && float_out[3]==44.0f);
    gamepkg_simd_f32x4_mul(float_a,float_b,float_out);
    CHECK(float_out[0]==10.0f && float_out[1]==40.0f && float_out[2]==90.0f && float_out[3]==160.0f);
    CHECK(gamepkg_simd_f32x4_sum(float_out)==300.0f);
    {
        uint32_t mask_a[4]={0xf0u,0x0fu,0xaau,0x55u},mask_b[4]={0x0fu,0x10u,0x55u,0xaau},mask_out[4]={0};
        float sub_b[4]={2.0f,4.0f,5.0f,8.0f},mixed[4]={-1.0f,2.0f,-3.0f,4.0f},one[4]={1.0f,2.0f,3.0f,4.0f},extra[4]={0};
        gamepkg_simd_u32x4_sub(simd_b,simd_a,simd_out);
        CHECK(simd_out[0]==9 && simd_out[1]==18 && simd_out[2]==27 && simd_out[3]==36);
        gamepkg_simd_u32x4_or(mask_a,mask_b,mask_out);
        CHECK(mask_out[0]==0xffu && mask_out[1]==0x1fu && mask_out[2]==0xffu && mask_out[3]==0xffu);
        gamepkg_simd_u32x4_shl(simd_a,2,mask_out);
        CHECK(mask_out[0]==4 && mask_out[1]==8 && mask_out[2]==12 && mask_out[3]==16);
        CHECK(gamepkg_simd_u32x4_wrapping_sum(simd_a)==10);
        gamepkg_simd_f32x4_div(float_a,sub_b,float_out);
        CHECK(float_out[0]==0.5f && float_out[1]==0.5f && float_out[2]==0.6f && float_out[3]==0.5f);
        gamepkg_simd_f32x4_abs(mixed,extra);
        CHECK(extra[0]==1.0f && extra[1]==2.0f && extra[2]==3.0f && extra[3]==4.0f);
        gamepkg_simd_f32x4_mul_add(one,float_b,one,extra);
        CHECK(extra[0]==11.0f && extra[1]==42.0f && extra[2]==93.0f && extra[3]==164.0f);
        CHECK(gamepkg_simd_f32x4_dot(one,float_b)==300.0f);
        CHECK(gamepkg_simd_f32x4_min(one)==1.0f && gamepkg_simd_f32x4_max(one)==4.0f);
    }
    CHECK(gamepkg_port_call(GAMEPKG_PORT_VERSION,0,0,reply,4)==4);
    CHECK(gamepkg_port_get_u32(reply)==GAMEPKG_PORT_ABI);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_GRANTS,0,0,reply,64)==48);
    CHECK(gamepkg_port_get_u64(reply)==rom && gamepkg_port_get_u32(reply+8)==3);
    gamepkg_port_put_u64(request,rom);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_FILE_SIZE,request,8,reply,8)==8);
    CHECK(gamepkg_port_get_u64(reply)==((uint64_t)1<<32)+41);
    gamepkg_port_put_u64(request+8,((uint64_t)1<<32)+37);
    gamepkg_port_put_u32(request+16,4);
    /* Request/reply aliasing must not invalidate the encoded request. */
    CHECK(gamepkg_port_call(GAMEPKG_PORT_FILE_READ,request,20,request,4)==4);
    CHECK(request[0]=='d' && request[1]=='i' && request[2]=='s' && request[3]=='c');
    gamepkg_port_put_u32(request,0);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_NETWORK,request,4,reply,4)==GAMEPKG_PORT_DENIED);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_WINDOW_STATE,0,0,reply,12)==12);
    CHECK(gamepkg_port_get_u32(reply)==1000 && gamepkg_port_get_u32(reply+4)==500);
    /* This fixture has no tick service, so presentation preferences are denied. */
    {
        uint32_t enabled=1u,mode=GAMEPKG_PORT_PRESENTATION_ADAPTIVE;
        CHECK(gamepkg_window_vsync_preference(&enabled)==GAMEPKG_PORT_DENIED);
        CHECK(enabled==1u);
        CHECK(gamepkg_window_set_vsync(0)==GAMEPKG_PORT_DENIED);
        CHECK(gamepkg_window_set_vsync(1)==GAMEPKG_PORT_DENIED);
        CHECK(gamepkg_window_set_vsync(2)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_window_presentation_mode(&mode)==GAMEPKG_PORT_DENIED);
        CHECK(mode==GAMEPKG_PORT_PRESENTATION_ADAPTIVE);
        CHECK(gamepkg_window_presentation_mode(NULL)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_window_set_presentation_mode(GAMEPKG_PORT_PRESENTATION_FIXED)==GAMEPKG_PORT_DENIED);
        CHECK(gamepkg_window_set_presentation_mode(GAMEPKG_PORT_PRESENTATION_ADAPTIVE)==GAMEPKG_PORT_DENIED);
        CHECK(gamepkg_window_set_presentation_mode(GAMEPKG_PORT_PRESENTATION_UNCAPPED)==GAMEPKG_PORT_DENIED);
        CHECK(gamepkg_window_set_presentation_mode(3u)==GAMEPKG_PORT_INVALID);
    }
    {
        uint64_t period=0,deadline=0,field=0,now=0,emitted=0;
        uint32_t fields=0,callbacks=0,i,id=0,standard=0,video_type=0,parity=0,pending=0;
        uint8_t glyph[12+5*7*4];
        uint8_t planes[4*4+4+4],thp_request[8+4*4+4+4],rgba[4*4*4];
        uint8_t events[48],identity[32],raster[52+40],texels[84],texture_copy[84];
        CHECK(gamepkg_vi_cadence(0,&period,&fields)==16);
        CHECK(period==16683350u && fields==2u);
        CHECK(gamepkg_thp_frame(0,100,2,&deadline,&callbacks)==24);
        CHECK(deadline==100u+2u*16683350u && callbacks==1u);
        CHECK(gamepkg_font_glyph(0,(uint32_t)'A',1,glyph,(uint32_t)sizeof glyph)==(int32_t)sizeof glyph);
        CHECK(gamepkg_port_get_u32(glyph)==5u && gamepkg_port_get_u32(glyph+4)==7u);
        CHECK(gamepkg_port_get_u32(glyph+8)==6u);
        for (i=0;i<16u;++i) planes[i]=0u;
        for (i=16u;i<24u;++i) planes[i]=128u;
        CHECK(gamepkg_thp_display(4,4,planes,thp_request,(uint32_t)sizeof thp_request,rgba,(uint32_t)sizeof rgba)==(int32_t)sizeof rgba);
        for (i=0;i<(uint32_t)sizeof rgba;++i) CHECK(rgba[i]==(i%4u==3u ? 255u : 0u));
        /* No gamepad is claimed in this fixture, so exact frames are denied. */
        CHECK(gamepkg_rumble_frame(0,1,2,1)==GAMEPKG_PORT_DENIED);
        CHECK(gamepkg_rumble_stop(0,1)==GAMEPKG_PORT_DENIED);
        /* Fixed-width presentation event records come from the host clock. */
        CHECK(gamepkg_present_configure(0,3,560,3)==0);
        CHECK(gamepkg_present_query(&standard,&video_type,&field,&parity,&now,&pending)==32);
        CHECK(standard==0u && video_type==0u && field==0u && parity==0u && pending==0u);
        CHECK(gamepkg_present_advance(100,&now,&emitted)==16);
        CHECK(now==100u && emitted==1u);
        CHECK(gamepkg_present_events(events,(uint32_t)sizeof events)==24);
        CHECK(gamepkg_port_get_u32(events)==2u);
        CHECK(gamepkg_port_get_u32(events+4)==3u);
        CHECK(gamepkg_port_get_u32(events+8)==560u);
        CHECK(gamepkg_present_clear()==0);
        CHECK(gamepkg_present_advance(16683350ULL,&now,&emitted)==16);
        CHECK(now==16683350ULL && emitted==1u);
        CHECK(gamepkg_present_events(events,(uint32_t)sizeof events)==24);
        CHECK(gamepkg_port_get_u32(events)==1u);
        /* JAudio controls are reviewed values, never DSP bytecode or pointers. */
        CHECK(gamepkg_jaudio_allocate(5,0,0,0,128,128,0,&id)==4 && id==0u);
        CHECK(gamepkg_jaudio_events(events,24)==24);
        CHECK(gamepkg_port_get_u32(events)==2u);
        CHECK(gamepkg_jaudio_stop(0)==0);
        /* J3D request builders are exercised here; this fixture has no GPU. */
        for (i=0;i<32u;++i) identity[i]=(uint8_t)i;
        CHECK(gamepkg_j3d_raster_header(raster,identity,1,1,1,0,0)==52);
        CHECK(gamepkg_j3d_raster_vertex(raster+52,0.0f,0.0f,0.0f,0.0f,0.0f,0.0f,0.0f,0.0f,0xffffffffu,gamepkg_j3d_nbt(0,0,0,0))==40);
        for (i=0;i<84u;++i) texels[i]=(uint8_t)i;
        CHECK(gamepkg_j3d_raster_texture(texture_copy,texels)==84);
        CHECK(memcmp(texels,texture_copy,84)==0);
    }
    gamepkg_port_put_u32(request,2);request[4]=0;request[5]=128;request[6]=255;request[7]=127;
    CHECK(gamepkg_port_call(GAMEPKG_PORT_AUDIO,request,8,0,0)==0);
    uint64_t stream=0;
    CHECK(gamepkg_port_audio_stream_create_with_rate(96000,1,2,&stream)==GAMEPKG_PORT_UNSUPPORTED);
    CHECK(stream==0);
    CHECK(gamepkg_port_audio_stream_create_with_rate(32000,1,2,&stream)==0 && stream!=0);
    gamepkg_port_put_u64(request,stream);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_AUDIO_STREAM_RELEASE,request,8,0,0)==0);
    CHECK(gamepkg_port_audio_stream_create(1,2,&stream)==0);
    gamepkg_port_put_u64(request,stream);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_AUDIO_STREAM_RELEASE,request,8,0,0)==0);
    CHECK(gamepkg_port_call(0xffffffffu,0,0,0,0)==GAMEPKG_PORT_UNSUPPORTED);
    CHECK(gamepkg_port_call(GAMEPKG_PORT_VERSION,0,1,reply,4)==GAMEPKG_PORT_INVALID);
    /* Generated 177-198 surface: exact request builders and local status
     * guards. The host arms for these operations are wired separately, so this
     * fixture checks only facts it owns and never assumes a service reply. */
    {
        uint8_t raster[676],glyph[32],kern[12],name[4];
        uint8_t base[64],mip1[16],mip2[4],tlut[512];
        uint64_t material=0,framebuffer=0,thp_stream=0,font=0;
        uint32_t i,supported=0,active=0,max_frames=0,flags=0,advance=0,glyph_count=0;
        for (i=0;i<64u;++i) base[i]=(uint8_t)i;
        for (i=0;i<16u;++i) mip1[i]=(uint8_t)(16u+i);
        for (i=0;i<4u;++i) mip2[i]=(uint8_t)(32u+i);
        for (i=0;i<512u;++i) tlut[i]=(uint8_t)(i^0xa5u);
        CHECK(gamepkg_j3d_raster_v2_header(raster,0x1122u,0x3344u,2u,1u,7u)==28);
        CHECK(gamepkg_port_get_u32(raster)==0x1122u && gamepkg_port_get_u32(raster+4)==0u);
        CHECK(gamepkg_port_get_u64(raster+8)==0x3344u);
        CHECK(gamepkg_port_get_u32(raster+16)==2u && gamepkg_port_get_u32(raster+20)==1u);
        CHECK(gamepkg_port_get_u32(raster+24)==7u);
        CHECK(gamepkg_j3d_raster_v2_vertex(raster+28,1u,2u,3u,4u,5u,6u,7u,8u,9u,10u,11u)==44);
        CHECK(gamepkg_port_get_u32(raster+28)==1u && gamepkg_port_get_u32(raster+64)==10u);
        CHECK(gamepkg_port_get_u32(raster+68)==11u);
        CHECK(gamepkg_j3d_raster_v2_texture(raster+72,base,mip1,mip2,1u,tlut,512u)==600);
        CHECK(raster[72]==0u && raster[135]==63u && raster[136]==16u && raster[151]==31u);
        CHECK(raster[152]==32u && raster[155]==35u);
        CHECK(gamepkg_port_get_u32(raster+156)==1u && gamepkg_port_get_u32(raster+160)==512u);
        CHECK(raster[164]==0xa5u && raster[675]==0x5au);
        CHECK(gamepkg_j3d_raster_v2(NULL,28,NULL,0,1,1)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_j3d_raster_v2(raster,600,NULL,0,8,1)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_j3d_framebuffer_create(0u,1u,0u,&framebuffer)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_j3d_framebuffer_clear(1u,8u,0u,0u,0u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_register(0u,1u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_register(5u,1u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_register(1u,0u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_capabilities(NULL,&active,&max_frames,&flags)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_host_vi_state(NULL,&active,&flags,&material,&active)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_drain(0u,reply,GAMEPKG_PORT_CALLBACK_EVENT_BYTES)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_drain(1u,reply,39u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_callback_pcm_read(1u,561u,reply,2268u)==GAMEPKG_PORT_INVALID);
        name[0]='c';name[1]='l';name[2]='i';name[3]='p';
        CHECK(gamepkg_thp_read_stream_create(1u,0u,1u,0u,2u,name,4u,&thp_stream)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_thp_read_stream_create(1u,0u,1u,512u,2u,name,0u,&thp_stream)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_thp_read_chunk(1u,0u,reply,GAMEPKG_PORT_THP_CHUNK_HEADER_BYTES)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_thp_read_status(0u,reply)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_thp_read_release(0u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_font_glyph_record(glyph,65u,0u,0u,1u,1u,6u,-1,2)==32);
        CHECK(gamepkg_port_get_u32(glyph)==65u && gamepkg_port_get_u32(glyph+20)==6u);
        CHECK(gamepkg_port_get_u32(glyph+24)==0xffffffffu && gamepkg_port_get_u32(glyph+28)==2u);
        CHECK(gamepkg_font_kern_record(kern,65u,66u,-3)==12);
        CHECK(gamepkg_port_get_u32(kern)==65u && gamepkg_port_get_u32(kern+4)==66u);
        CHECK(gamepkg_port_get_u32(kern+8)==0xfffffffdu);
        CHECK(gamepkg_font_atlas_glyph(0u,65u,5u,reply,28u)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_font_atlas_measure(0u,NULL,1u,2u,&advance,&glyph_count)==GAMEPKG_PORT_INVALID);
        CHECK(gamepkg_font_atlas_release(0u)==GAMEPKG_PORT_INVALID);
        CHECK(material==0u && framebuffer==0u && thp_stream==0u && font==0u);
        CHECK(supported==0u && max_frames==0u && flags==0u && advance==0u && glyph_count==0u);
    }
    return 0;
}
