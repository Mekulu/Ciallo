use super::uniforms::Uniforms;
use std::{
    ffi::{c_void, CStr},
    mem::size_of,
    slice,
};
use windows::{
    core::{s, Error, Result, HRESULT, PCSTR},
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct3D::{
                Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3},
                ID3DBlob, ID3DInclude, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            },
            Direct3D11::*,
            Dxgi::Common::*,
        },
    },
};

const SOURCE: &str = concat!(
    include_str!("adaptive.hlsl"),
    "\n",
    include_str!("optics.hlsl"),
    "\n",
    include_str!("studio.hlsl")
);
const SHELL_SOURCE: &str = concat!(include_str!("adaptive.hlsl"), "\n", include_str!("shell.hlsl"));

pub fn fail(message: impl AsRef<str>) -> Error {
    Error::new(HRESULT(0x80004005u32 as i32), message.as_ref())
}

fn bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

fn compile(source: &str, entry: PCSTR, target: PCSTR, flags: u32) -> Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    let hr = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("Glass Studio"),
            None,
            None::<&ID3DInclude>,
            entry,
            target,
            flags,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(error) = hr {
        let details = errors
            .as_ref()
            .map(|blob| String::from_utf8_lossy(bytes(blob)));
        let name = unsafe { CStr::from_ptr(entry.0.cast()).to_string_lossy() };
        return Err(fail(format!(
            "HLSL {name}: {}",
            details.as_deref().unwrap_or(&error.to_string())
        )));
    }
    code.ok_or_else(|| fail("D3DCompile returned no bytecode"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Pixels {
    fn viewport(self) -> D3D11_VIEWPORT {
        D3D11_VIEWPORT {
            TopLeftX: self.x as f32,
            TopLeftY: self.y as f32,
            Width: self.w as f32,
            Height: self.h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }
    }
    fn rect(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.w as i32,
            bottom: self.y + self.h as i32,
        }
    }
}

#[derive(Clone)]
pub struct Texture {
    pub image: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub rtv: Option<ID3D11RenderTargetView>,
    pub size: [u32; 2],
}

impl Texture {
    pub fn new(
        device: &ID3D11Device,
        size: [u32; 2],
        render_target: bool,
        mips: bool,
    ) -> Result<Self> {
        let mut image = None;
        let mut srv = None;
        let mut rtv = None;
        let bind = D3D11_BIND_SHADER_RESOURCE.0
            | if render_target {
                D3D11_BIND_RENDER_TARGET.0
            } else {
                0
            };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: if mips { 0 } else { 1 },
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind as u32,
            MiscFlags: if mips {
                D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32
            } else {
                0
            },
            ..Default::default()
        };
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut image))?;
            let image = image.unwrap();
            device.CreateShaderResourceView(&image, None, Some(&mut srv))?;
            if render_target {
                device.CreateRenderTargetView(&image, None, Some(&mut rtv))?;
            }
            Ok(Self {
                image,
                srv: srv.unwrap(),
                rtv,
                size,
            })
        }
    }

    pub fn full(&self) -> Pixels {
        Pixels {
            x: 0,
            y: 0,
            w: self.size[0],
            h: self.size[1],
        }
    }
}

pub struct Pipeline {
    vertex: ID3D11VertexShader,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    constants: ID3D11Buffer,
    blend: ID3D11BlendState,
    pub optics: Option<ID3D11PixelShader>,
    pub controls: Option<ID3D11PixelShader>,
    pub card: Option<ID3D11PixelShader>,
    pub background: Option<ID3D11PixelShader>,
    pub composite: Option<ID3D11PixelShader>,
    #[allow(dead_code)]
    pub shell_down: Option<ID3D11PixelShader>,
    #[allow(dead_code)]
    pub shell_up: Option<ID3D11PixelShader>,
    #[allow(dead_code)]
    pub shell_stats: Option<ID3D11PixelShader>,
}

impl Pipeline {
    pub fn new(device: &ID3D11Device, studio: bool) -> Result<Self> {
        Self::build(device, studio, false)
    }

    pub(crate) fn for_shell(device: &ID3D11Device) -> Result<Self> {
        Self::build(device, false, true)
    }

    fn build(device: &ID3D11Device, studio: bool, shell: bool) -> Result<Self> {
        let vs = compile(if shell { SHELL_SOURCE } else { SOURCE }, s!("fullscreen"), s!("vs_5_0"), D3DCOMPILE_OPTIMIZATION_LEVEL3)?;
        let make_ps = |source: &str, entry| {
            let shader = compile(source, entry, s!("ps_5_0"), D3DCOMPILE_OPTIMIZATION_LEVEL3)?;
            let mut output = None;
            unsafe {
                device.CreatePixelShader(
                    bytes(&shader),
                    None::<&ID3D11ClassLinkage>,
                    Some(&mut output),
                )?;
            }
            Ok::<_, Error>(output.unwrap())
        };
        let optics = if shell {
            Some(make_ps(SHELL_SOURCE, s!("shellGlassPixel"))?)
        } else {
            Some(make_ps(SOURCE, if studio { s!("glassPixel") } else { s!("cialloGlassPixel") })?)
        };
        let controls = if shell { None } else { Some(make_ps(SOURCE, s!("controlPixel"))?) };
        let card_source = format!("#define STUDIO_CARD\n{SOURCE}");
        let card = studio
            .then(|| make_ps(&card_source, s!("glassPixel")))
            .transpose()?;
        let background = studio
            .then(|| make_ps(SOURCE, s!("backgroundPixel")))
            .transpose()?;
        let composite = Some(make_ps(
            if shell { SHELL_SOURCE } else { SOURCE },
            s!("compositePixel"),
        )?);
        let shell_down = shell
            .then(|| make_ps(SHELL_SOURCE, s!("shellBlurDownPixel")))
            .transpose()?;
        let shell_up = shell
            .then(|| make_ps(SHELL_SOURCE, s!("shellBlurUpPixel")))
            .transpose()?;
        let shell_stats = shell
            .then(|| make_ps(SHELL_SOURCE, s!("shellStatsPixel")))
            .transpose()?;
        let (mut vertex, mut constants, mut sampler, mut raster, mut blend) =
            (None, None, None, None, None);
        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MaxLOD: f32::MAX,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        unsafe {
            device.CreateVertexShader(
                bytes(&vs),
                None::<&ID3D11ClassLinkage>,
                Some(&mut vertex),
            )?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Uniforms>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    ScissorEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
        }
        Ok(Self {
            vertex: vertex.unwrap(),
            sampler: sampler.unwrap(),
            raster: raster.unwrap(),
            constants: constants.unwrap(),
            blend: blend.unwrap(),
            optics,
            controls,
            card,
            background,
            composite,
            shell_down,
            shell_up,
            shell_stats,
        })
    }

    pub fn unbind(context: &ID3D11DeviceContext) {
        unsafe {
            context.PSSetShaderResources(0, Some(&[None, None, None, None]));
            context.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        }
    }

    pub fn draw(
        &self,
        context: &ID3D11DeviceContext,
        target: &ID3D11RenderTargetView,
        roi: Pixels,
        shader: &ID3D11PixelShader,
        u: &Uniforms,
        textures: [Option<&Texture>; 4],
        alpha: bool,
    ) {
        debug_assert!(roi.w > 0 && roi.h > 0);
        let views = textures.map(|texture| texture.map(|t| t.srv.clone()));
        unsafe {
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.RSSetState(&self.raster);
            context.OMSetRenderTargets(
                Some(&[Some(target.clone())]),
                None::<&ID3D11DepthStencilView>,
            );
            context.RSSetViewports(Some(&[roi.viewport()]));
            context.RSSetScissorRects(Some(&[roi.rect()]));
            context.OMSetBlendState(alpha.then_some(&self.blend), None, u32::MAX);
            context.PSSetShader(shader, None);
            context.PSSetShaderResources(0, Some(&views));
            context.UpdateSubresource(
                &self.constants,
                0,
                None,
                (u as *const Uniforms).cast::<c_void>(),
                0,
                0,
            );
            context.Draw(3, 0);
        }
        Self::unbind(context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_shader_constant_buffers_match_and_the_shell_compiles_without_diagnostics() {
        use std::mem::offset_of;
        let layout = |source: &'static str| {
            source.split_once("cbuffer Lens : register(b0) {").unwrap().1
                .split_once('}').unwrap().0.lines()
                .filter_map(|line| line.trim().strip_prefix("float4 "))
                .map(|line| line.split_once(';').unwrap().0)
                .collect::<Vec<_>>()
        };
        let shell = layout(SHELL_SOURCE);
        let optics = layout(SOURCE);
        assert_eq!(shell, optics);
        assert_eq!(&shell[shell.len() - 3..], ["uLiquidGlassDepth", "uLiquidGlassLens", "uLiquidGlassEdge"]);
        let slots: usize = shell.iter().map(|entry| {
            entry.split_once('[').map_or(1, |(_, size)| size.trim_end_matches(']').parse().unwrap())
        }).sum();
        assert_eq!(size_of::<Uniforms>(), 16 * slots);
        assert_eq!(offset_of!(Uniforms, liquidglass_depth), 16 * (slots - 3));
        assert_eq!(offset_of!(Uniforms, liquidglass_lens), 16 * (slots - 2));
        assert_eq!(offset_of!(Uniforms, liquidglass_edge), 16 * (slots - 1));

        let flags = D3DCOMPILE_OPTIMIZATION_LEVEL3
            | windows::Win32::Graphics::Direct3D::Fxc::D3DCOMPILE_WARNINGS_ARE_ERRORS;
        compile(SHELL_SOURCE, s!("shellGlassPixel"), s!("ps_5_0"), flags).unwrap();
        for entry in [s!("cialloGlassPixel"), s!("controlPixel")] {
            compile(SOURCE, entry, s!("ps_5_0"), D3DCOMPILE_OPTIMIZATION_LEVEL3).unwrap();
        }
    }
}
