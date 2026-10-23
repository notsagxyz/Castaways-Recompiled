# The Sims 2: Castaway (Wii PAL): notas del port nativo para PC

Estado al 2026-10-22. Este documento resume lo que hicimos, cómo funciona Aurora y cómo seguir.

## 1. Qué es este proyecto

- Es un port **nativo** (no emulado ni interpretado) de *The Sims 2: Castaway* (Wii, PAL).
- El código PowerPC del juego se traduce a C++ con un **recompilador estático**. Ese C++ se compila con clang (llvm-mingw) y corre directo en la CPU.
- Las funciones del SDK de Wii (OS, GX, DVD, VI, AX, NAND…) se reemplazan por implementaciones nativas (HLE) en `runtime/`.
- El render gráfico (GX) lo hace **Aurora**, una reimplementación de GX sobre WebGPU (Dawn). Usa D3D12 o Vulkan en Windows.
- Objetivo a futuro: llevarlo a **celulares**. Por eso el rendimiento importa mucho y todo efecto gráfico debe poder apagarse.

### Rutas

| Qué | Dónde |
|---|---|
| Árbol del port (fork de patchzyy/wiicompiled, git en la rama `castaway-port`) | `E:\SimsPort\wiicompiled` |
| Decomp de referencia (`symbols.txt` = oráculo de direcciones) | `E:\SimsPort\Castaway` |
| Aurora (fork local) | `wiicompiled\aurora-main` |
| Runtime / HLE | `wiicompiled\runtime\src` |
| Scripts del proyecto | `wiicompiled\projects\castaway` |
| Config del usuario | `%LOCALAPPDATA%\WiiCompiled\Config.toml` |
| Caché, logs y NAND (partidas guardadas) | `%LOCALAPPDATA%\WiiCompiled\{Cache,Logs,NAND}` |

## 2. Compilar y ejecutar

- `build_castaway.bat`: build normal en `native-build\`.
- `build_castaway_pgo_gen.bat`: build instrumentado PGO en `native-build-pgo\`. Al jugar con él se escriben `pgo\*.profraw`, un archivo por módulo (`%m`), con volcado cada 20 s.
- Después se mezcla el perfil: `llvm-profdata merge` → `pgo\castaway.profdata`.
- `build_castaway_pgo_use.bat`: build optimizado con PGO en `native-build-pgo-use\`. **Es el más rápido** y el que se usa para jugar. Habría que regenerar el perfil cuando cambie mucho el código.
- `projects/castaway/retranslate.sh`: re-traduce el código PPC. Hace falta cuando cambian las *direcciones* de hooks (`REGISTER_NATIVE_FUNCTION_AS` / `PPC_NATIVE_OVERRIDE`).
  - Se corre con `DOTNET_ROLL_FORWARD=Major`.
  - Los flags de ABI narrowing van en 0: probados, son ~10 % **más lentos**.
- Antes de linkear hay que matar `WiiCompiled.exe`, si no el exe queda bloqueado.
- Git: rama `castaway-port` sobre la historia de wiicompiled. `generated/`, `build/`, `native-build*/`, `pgo/`, `toolchain/` y `Dependencies/` están en `.gitignore`. Lo que sale del juego (C++ traducido, blobs de datos, perfiles PGO, capturas) **nunca** se commitea.

### Scripts útiles (`projects/castaway`)

- `play_session.ps1 [-NativeHz N] [-BuildDir dir]`: el usuario juega y Claude revisa capturas y logs.
- `bench_load.ps1 [-Worker 0|1] [-Hz N] [-BuildDir dir]`: benchmark reproducible.
  - Carga la partida guardada, que ya mira hacia la zona pesada.
  - Mide FPS y saca la captura `shot_bench.png`.
- `run_script.ps1`: secuencias de teclas, mouse y capturas.
- `run_and_capture.ps1`: capturas por tiempo.
- `notify.ps1`: sonido de Windows cuando le toca probar al usuario.
- `CASTAWAY_PROFILE=1`: profiler de muestreo en el proceso, en `runtime/src/castaway_profiler.cpp`.
  - Muestrea todos los hilos cada 2 ms y escribe `castaway_profile.txt` como módulo+offset.
  - Script de análisis: `projects/castaway/gameprof.py` (copiado del scratchpad; todavía tiene rutas fijas a archivos de símbolos de esa sesión).

### Variables de entorno

- `CASTAWAY_NATIVE_HZ`: fuerza los FPS nativos.
- `CASTAWAY_GX_WORKER=0`: desactiva el hilo de GX.
- `CASTAWAY_PRESENT_PACE=1`: vuelve a esperar el retrace al presentar.

## 3. Lo que se hizo (cronológico, resumido)

1. **Arranque y compatibilidad.** El runtime venía cableado a direcciones de Mario Kart Wii.
   - `remap_hle.py` remapeó los hooks por nombre.
   - Los globals del SDK se remapearon a mano.
   - Se agregó un punto de preempción en `EEngine::Idle` y el callback de breakpoint del CP se entrega diferido.
   - Se arreglaron skinning, cursor y suelo negro. Funcionan los menús 3D, Crear Tripulación y el guardado.
2. **Opciones.** Un panel ImGui reemplaza "Créditos" (`castaway_options.cpp`).
   - Envuelve `MMUTarget::OnButtonSelect`/`Update` y llama a `mmuHide`/`mmuShow`, así se ve la isla detrás y no los créditos.
   - Filas: FPS, resolución, iluminación por píxel, Shaders y mostrar FPS.
3. **FPS nativos.** El motor de EA usa `_dt = d_retraces × _retracetime` (`0x805DBEA8`; `_tvHZ` en `0x805DC098`).
   - El VI corre a 3 × FPS objetivo y hay un limitador de frames en el hook de `EEngine::PreFrameUpdate`.
   - Opciones: Original (50) / 60 / 100 / 120 / 144. Se guarda en `castaway_fps` (por defecto 100) y cambia en vivo.
   - Caminar más rápido al alejar la cámara es intencional (`kCameraZoomVelocityFactor`); se deja así.
4. **Música en loop.** El HLE de `DVDReadAsyncPrio` llamaba al callback de forma síncrona.
   - Ahora el callback de stream `0x802CE774` se encola y se entrega desde el loop Idle.
   - Diferir *todos* los callbacks cuelga los loaders.
5. **Intro.** Se saltan los avisos de la correa y del nunchuk; queda el logo de EA.
   - Esos estados (`TheSimsNGCHealthWarningState`, `TheSimsWiiNunchuckRequiredState`) arrancan el fade-out de su Fader (+36) en el primer update.
   - Se quitó la pantalla "WiiCompiled".
6. **Rendimiento.** En la vista pesada pasó de ~63 a ~137–142 FPS:
   - Hilo de decodificación GX en Aurora: +20 %.
   - Throttle del bombeo de eventos SDL a 8 ms: ~+10 %.
   - `Castaway_ClearEfbForShadowPass` usa `AuroraClearEfb` en vez de crear una textura de copia por frame: gran mejora.
   - `DCInvalidateRange` ya no barre GX.
   - PGO.
   - Se probó el ABI narrowing del traductor y se revirtió (era más lento).
7. **Bajón al cambiar de isla (bug del juego).** El contador `SyncPerEntity` (`0x80540CF4`) se filtraba y forzaba `GXDrawDone` en cada batch.
   - `RepairSyncPerEntityCounter` lo resetea a la profundidad de `CasScene`.
   - Lo hace cuando lleva más de 60 frames por encima, y también corrige valores negativos.
8. **Descartado por el usuario:** antialiasing (MSAA solo admite 1x/4x en WebGPU) y quitar el LOD de plantas.
9. **Intentos de efectos gráficos (todos descartados el 2026-10-22).** Ver la sección 5.

## 4. Cómo funciona Aurora (lo importante)

### Flujo de un frame

1. El juego llama funciones GX. El HLE las escribe a un **FIFO** o llama display lists (`GXCallDisplayList`).
2. `lib/gx/fifo.cpp` decodifica los comandos. Con el **worker asíncrono** (`aurora_set_async_gx_decode`) lo hace en otro hilo.
   - `sync()` espera a que el worker termine. Se usa antes de leer estado GX o tomar el mutex del renderer.
   - El orden de locks importa; hubo deadlocks.
3. `command_processor.cpp` convierte cada draw en un `PipelineConfig`.
   - `populate_pipeline_config` está en `gx.cpp`.
   - `resolve_pipeline_state` memoriza el resultado por `pipelineStateGeneration`. Si un dato nuevo influye en el shader, **hay que agregarlo a esa memo**.
4. `ShaderConfig` (`gx.hpp`) es la clave del shader. `shader.cpp::build_shader` genera WGSL por config:
   - El vertex shader carga atributos desde storage buffers: `in_pos`, `in_pnmtxidx`, etc.
   - Posición: `mv_pos = vec4(in_pos,1) * ubuf.postex_mtx[in_pnmtxidx]` (espacio de vista), luego `out.pos = mv_pos * ubuf.proj`.
   - El fragment shader emula las etapas TEV, guarda el color final en `prev` y después aplica fog y alpha compare.
   - El uniform (`struct Uniform`) empieza con `vtx_start, current_pnmtx, render_viewport_size, logical_viewport_size, pad: vec2u, array_start[12]`.
   - Lo escribe `shader_info.cpp::build_uniform`; el tamaño lo calcula `build_shader_info`.
5. Si cambia el layout de `ShaderConfig`/`PipelineConfig`, hay que subir `GXPipelineConfigVersion` (`pipeline.hpp`). Así se invalida la caché de pipelines en disco.
6. **Texturas:** `gx.cpp` convierte y cachea (`resolve_static_texture`, `resolve_static_palette_texture`) y produce un `TextureRef` (`gfx/texture.hpp`).
7. **Presentación** (`aurora.cpp`): `encode_presentation_snapshot` dibuja `presentSource` (el XFB) a la `PresentationImage` con `g_CopyPipeline`, luego ImGui encima; el presenter copia al swapchain.
8. **Pasadas de render** (`gfx/common.cpp`): cada frame es una lista de `RenderPass` con sus comandos.
   - `resolve_pass` (copias EFB) termina la pasada actual y abre otra que continúa sobre los mismos targets.
   - Se codifican después de sellar el frame (`render_impl`), en el hilo de render.
   - El depth del EFB es `Depth32Float` y se puede samplear (`TextureBinding`).
   - Los pipelines GX usan los grupos 0 (storage), 1 (uniform) y 2 (texturas); el grupo 3 está libre.
9. **Copias EFB:** `GXCopyTex`/`GXCopyDisp` en `runtime/src/hle/gx/gx_copy.cpp`. Las copias quedan solo en GPU salvo las chicas tipo sonda.
   - `AuroraClearEfb` limpia el EFB con un solo draw.

### Reemplazo y volcado de texturas (estilo Dolphin)

- `Config.toml [video]`: `texture_replacements = true` y `texture_dumps = true`.
- Los volcados van a `Cache\texture_dumps\tex1_WxH_<hashTextura>[_<hashPaleta>]_<formato>.dds`.
  - El hash es XXH64 del nivel base.
- Los reemplazos se ponen en `%LOCALAPPDATA%\WiiCompiled\texture_replacements\` con el mismo nombre (.dds o .png). Sirve para texturas HD.
- Las texturas de plantas son CI8 (formato 9) en escala de grises con paleta. Hay pares con el mismo hash de textura y distinta paleta.

### APIs que agregamos en `include/aurora/gfx.h`

- `aurora_set_async_gx_decode` y `aurora_gx_sync`.
- `AuroraCallDisplayListTransient`.
- `AuroraClearEfb(r,g,b,a,depth24)`.
- `aurora_set_per_pixel_lighting(bool)`: antes de iniciar, requiere reiniciar.

## 5. Efectos gráficos: lo que se probó (todo descartado)

El 2026-10-22 el usuario pidió **descartar todos los efectos** y volver al juego como andaba. El código se revirtió a mano (los efectos nunca se commitearon): no queda nada de postfx, viento, agua, etiquetado de materiales ni snapshot de escena. `GXPipelineConfigVersion` quedó en 22 para invalidar la caché vieja. El usuario confirmó que el juego corre normal.

Lo que se aprendió, por si se retoma:

### Qué no quiere el usuario

- Filtros de pantalla tipo ENB/ReShade (bloom, tonemap, viñeta sobre la imagen final): tocan el HUD y los menús.
- Si se retoma, quiere efectos dentro del render, por material, como los shader packs de Minecraft o Proper Shaders de GTA SA. Investigar y proponer antes; un efecto a la vez, medir FPS, avisar con `notify.ps1`.

### Técnicas probadas

- **Postfx** (bloom, rayos de sol por máscara de pantalla, ACES, viñeta) en `encode_presentation_snapshot`: ~3 FPS de costo, pero parecía un filtro.
- **Etiquetado de materiales por hash de textura** (XXH64 del nivel base, el mismo de los volcados) → bit en `ShaderConfig` → código WGSL extra por material. Funciona.
  - Si un dato nuevo influye en el shader, hay que agregarlo a la memo de `resolve_pipeline_state`, porque bindear texturas no sube `pipelineStateGeneration`.
- **Viento** desplazando `in_pos` en espacio de modelo según la altura.
  - Problemas: los árboles y palmeras **ya los anima el juego**. Un tronco inclinado se deformaba en zigzag cuando la fase variaba por vértice. En el menú la cámara está muy cerca de las hojas grandes y se movían demasiado.
- **Agua** (olas, ripples procedurales, fresnel, reflejo de cielo, brillo del sol). En calidad alta, además: refracción, color por espesor y espuma. Para eso se cortaba la pasada del EFB en el primer draw de agua y se copiaban color y depth al grupo 3.
  - El agua es opaca: triangle strip de 197 vértices, sin blend, depth write activo, 4 etapas TEV.

### Hashes de textura identificados (cuidado)

| Hash | Qué es en realidad |
|---|---|
| `d384142dd54cd266` | Parecía agua, pero es una **capa del cielo** |
| `c1feee20e32518c8` | Fondo del menú de idioma (imagen 2D del mar) |
| `b0851a5a2951b86d` | Cáusticas cian: superficie de agua lejana (horizonte) |
| `042ea9775fd7f1d5` | Gradiente azul 64×64: no es la laguna del menú |
| `5f62514fb96ca3c4` / `1d0d475fdba54675` / `607b6d35e7c4e5af` | Uno es la laguna del menú y otro se usa en la arena. Sin confirmar cuál. |
| `de62bc…`, `07eff6…`, `8697e7…`, `af0dd3…`, etc. | Plantas del suelo (pasto, arbustos, taro, helecho) |

### Datos del juego útiles (`symbols.txt`)

- El juego ya tiene su propio shadow map: `ERLevel::DrawToShadowMap`, `EGraphics::GetShadowMapTexture`, `EInstance::DrawShadow`.
- Sol y hora: `ERLevel::GetSunLight`, `ERLevel::GetSun`, `WeatherManager::GetSunDirection`, `cSimulator::GetTimeOfDay`, `ERLevel::InterpolateLevelLighting`.
- Cámara: `CasScene::UpdateCamera`, `ESimsCam`, `CameraDirector::UpdateCameraPosAndFOV`.

### Herramienta útil

- Volcado de texturas: `texture_replacements = true` y `texture_dumps = true` en `Config.toml`. Después, armar hojas de contacto con Pillow (`python` de PowerShell) para identificar texturas a ojo.
- Restaurar el config después.

## 6. Trampas conocidas

- Bugs con direcciones `0x803xxxxx` suelen ser restos de MKWii: mapear con `symbols.txt` de Castaway (`remap_report.txt` lista lo que queda sin mapear).
- Las capturas con PrintWindow pueden salir **viejas** con este swapchain.
- No llamar `OwnerSetNextState` directo para saltar estados; usar el Fader.
- OBS u otro juego abierto arruinan los benchmarks.
- En PowerShell 5.1, `Set-Content -Encoding utf8` agrega BOM. Para `Config.toml` conviene escribir sin BOM.
- Los heredocs de Python con `"\n"` dentro de strings C++ se rompen; mejor usar la herramienta Edit.
- El Python de Git Bash no tiene Pillow; usar el de PowerShell (`python`, sin `-I`).
- Para colgadas: `toolchain\llvm-mingw\bin\lldb.exe` attach. Los fibers no se ven.

## 7. Flujo de trabajo con el usuario

- El usuario juega y prueba. Claude compila, mide y revisa logs y capturas.
- Cuando le toca probar al usuario, sonar `notify.ps1`.
- Idioma: español.
