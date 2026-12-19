//! Port del algoritmo clásico de análisis ReplayGain de MP3Gain.
//!
//! Reproduce [`gain_analysis.c`](../../../legacy/mp3gain/gain_analysis.c) de forma exacta:
//! ventana RMS de 50 ms, 100 pasos por dB, percentil 0,95, `PINK_REF = 64.82`,
//! filtros Yule de orden 10 y Butterworth de orden 2 con las mismas tablas, y
//! la misma acumulación en punto flotante. El estado histórico de álbum se
//! conserva al cambiar la frecuencia de muestreo, igual que en el legado.

#![forbid(unsafe_code)]

use std::fmt;

use mp3gain_core::{Error, Result};

/// Valor centinela devuelto por el análisis cuando no hay muestras suficientes.
pub const GAIN_NOT_ENOUGH_SAMPLES: f64 = -24601.0;

/// Constante de calibración de ReplayGain clásico.
pub const PINK_REF: f64 = 64.82;

/// Pasos de histograma por dB.
const STEPS_PER_DB: usize = 100;

/// Rango máximo del histograma en dB.
const MAX_DB: usize = 120;

/// Número de bins del histograma.
const HIST_SIZE: usize = STEPS_PER_DB * MAX_DB;

/// Percentil usado para calcular la ganancia recomendada.
const RMS_PERCENTILE: f64 = 0.95;

/// Orden del filtro Yule.
const YULE_ORDER: usize = 10;

/// Orden del filtro Butterworth.
const BUTTER_ORDER: usize = 2;

/// Orden máximo de los filtros.
const MAX_ORDER: usize = YULE_ORDER;

/// Máximo de muestras por ventana RMS: 96 kHz durante 50 ms, más una.
const MAX_SAMPLES_PER_WINDOW: usize = 96 * 50 + 1;

/// Longitud de los buffers de trabajo: historia del filtro más una ventana.
const WORK_LEN: usize = MAX_ORDER + MAX_SAMPLES_PER_WINDOW;

/// Longitud de los buffers de preentrada (historia más bloque actual).
const PREBUF_LEN: usize = MAX_ORDER * 2;

/// Índices de frecuencia de muestreo, en el mismo orden que las tablas.
fn frequency_index(sample_rate: u32) -> Option<usize> {
    match sample_rate {
        96_000 => Some(0),
        88_200 => Some(1),
        64_000 => Some(2),
        48_000 => Some(3),
        44_100 => Some(4),
        32_000 => Some(5),
        24_000 => Some(6),
        22_050 => Some(7),
        16_000 => Some(8),
        12_000 => Some(9),
        11_025 => Some(10),
        8_000 => Some(11),
        _ => None,
    }
}

/// Tablas Yule del algoritmo clásico, indexadas por [`frequency_index`].
const AB_YULE: [[f64; 2 * YULE_ORDER + 1]; 12] = [
    [
        0.006471345933032,
        -7.22103125152679,
        -0.02567678242161,
        24.7034187975904,
        0.049805860704367,
        -52.6825833623896,
        -0.05823001743528,
        77.4825736677539,
        0.040611847441914,
        -82.0074753444205,
        -0.010912036887501,
        63.1566097101925,
        -0.00901635868667,
        -34.889569769245,
        0.012448886238123,
        13.2126852760198,
        -0.007206683749426,
        -3.09445623301669,
        0.002167156433951,
        0.340344741393305,
        -0.000261819276949,
    ],
    [
        0.015415414474287,
        -7.19001570087017,
        -0.07691359399407,
        24.4109412087159,
        0.196677418516518,
        -51.6306373580801,
        -0.338855114128061,
        75.3978476863163,
        0.430094579594561,
        -79.4164552507386,
        -0.415015413747894,
        61.0373661948115,
        0.304942508151101,
        -33.7446462547014,
        -0.166191795926663,
        12.8168791146274,
        0.063198189938739,
        -3.01332198541437,
        -0.015003978694525,
        0.223619893831468,
        0.001748085184539,
    ],
    [
        0.021776466467053,
        -5.74819833657784,
        -0.062376961003801,
        16.246507961894,
        0.107731165328514,
        -29.9691822642542,
        -0.150994515142316,
        40.027597579378,
        0.170334807313632,
        -40.3209196052655,
        -0.157984942890531,
        30.8542077487718,
        0.121639833268721,
        -17.5965138737281,
        -0.074094040816409,
        7.10690214103873,
        0.031282852041061,
        -1.82175564515191,
        -0.00755421235941,
        0.223619893831468,
        0.00117925454213,
    ],
    [
        0.038575994352,
        -3.84664617118067,
        -0.02160367184185,
        7.81501653005538,
        -0.00123395316851,
        -11.34170355132042,
        -0.00009291677959,
        13.05504219327545,
        -0.01655260341619,
        -12.28759895145294,
        0.02161526843274,
        9.4829380631979,
        -0.02074045215285,
        -5.87257861775999,
        0.00594298065125,
        2.75465861874613,
        0.00306428023191,
        -0.86984376593551,
        0.00012025322027,
        0.13919314567432,
        0.00288463683916,
    ],
    [
        0.0541865640643,
        -3.47845948550071,
        -0.02911007808948,
        6.36317777566148,
        -0.00848709379851,
        -8.54751527471874,
        -0.00851165645469,
        9.4769360780128,
        -0.00834990904936,
        -8.81498681370155,
        0.02245293253339,
        6.85401540936998,
        -0.02596338512915,
        -4.39470996079559,
        0.01624864962975,
        2.19611684890774,
        -0.00240879051584,
        -0.75104302451432,
        0.00674613682247,
        0.13149317958808,
        -0.00187763777362,
    ],
    [
        0.15457299681924,
        -2.37898834973084,
        -0.09331049056315,
        2.84868151156327,
        -0.06247880153653,
        -2.64577170229825,
        0.02163541888798,
        2.23697657451713,
        -0.05588393329856,
        -1.67148153367602,
        0.04781476674921,
        1.00595954808547,
        0.00222312597743,
        -0.45953458054983,
        0.03174092540049,
        0.16378164858596,
        -0.01390589421898,
        -0.05032077717131,
        0.00651420667831,
        0.0234789740702,
        -0.00881362733839,
    ],
    [
        0.30296907319327,
        -1.61273165137247,
        -0.22613988682123,
        1.0797749225997,
        -0.08587323730772,
        -0.2565625775407,
        0.03282930172664,
        -0.1627671912044,
        -0.00915702933434,
        -0.22638893773906,
        -0.02364141202522,
        0.39120800788284,
        -0.00584456039913,
        -0.22138138954925,
        0.06276101321749,
        0.04500235387352,
        -0.00000828086748,
        0.02005851806501,
        0.00205861885564,
        0.00302439095741,
        -0.02950134983287,
    ],
    [
        0.33642304856132,
        -1.49858979367799,
        -0.2557224142557,
        0.87350271418188,
        -0.11828570177555,
        0.12205022308084,
        0.11921148675203,
        -0.80774944671438,
        -0.07834489609479,
        0.47854794562326,
        -0.0046997791438,
        -0.12453458140019,
        -0.0058950022444,
        -0.04067510197014,
        0.05724228140351,
        0.08333755284107,
        0.00832043980773,
        -0.04237348025746,
        -0.0163538138454,
        0.02977207319925,
        -0.0176017656815,
    ],
    [
        0.4491525660845,
        -0.62820619233671,
        -0.14351757464547,
        0.29661783706366,
        -0.22784394429749,
        -0.372563729424,
        -0.01419140100551,
        0.00213767857124,
        0.04078262797139,
        -0.42029820170918,
        -0.12398163381748,
        0.22199650564824,
        0.04097565135648,
        0.00613424350682,
        0.10478503600251,
        0.06747620744683,
        -0.01863887810927,
        0.05784820375801,
        -0.03193428438915,
        0.03222754072173,
        0.00541907748707,
    ],
    [
        0.56619470757641,
        -1.04800335126349,
        -0.75464456939302,
        0.29156311971249,
        0.1624213774223,
        -0.26806001042947,
        0.16744243493672,
        0.00819999645858,
        -0.18901604199609,
        0.45054734505008,
        0.3093178284183,
        -0.33032403314006,
        -0.27562961986224,
        0.0673936833311,
        0.00647310677246,
        -0.04784254229033,
        0.08647503780351,
        0.01639907836189,
        -0.0378898455484,
        0.01807364323573,
        -0.00588215443421,
    ],
    [
        0.58100494960553,
        -0.51035327095184,
        -0.53174909058578,
        -0.31863563325245,
        -0.14289799034253,
        -0.20256413484477,
        0.17520704835522,
        0.1472815413433,
        0.02377945217615,
        0.38952639978999,
        0.15558449135573,
        -0.23313271880868,
        -0.25344790059353,
        -0.05246019024463,
        0.01628462406333,
        -0.02505961724053,
        0.06920467763959,
        0.02442357316099,
        -0.03721611395801,
        0.01818801111503,
        -0.00749618797172,
    ],
    [
        0.53648789255105,
        -0.2504987195602,
        -0.42163034350696,
        -0.43193942311114,
        -0.00275953611929,
        -0.03424681017675,
        0.04267842219415,
        -0.04678328784242,
        -0.10214864179676,
        0.26408300200955,
        0.14590772289388,
        0.15113130533216,
        -0.02459864859345,
        -0.17556493366449,
        -0.11202315195388,
        -0.18823009262115,
        -0.04060034127,
        0.05477720428674,
        0.0478866554818,
        0.0470440968812,
        -0.02217936801134,
    ],
];

/// Tablas Butterworth del algoritmo clásico, indexadas por [`frequency_index`].
const AB_BUTTER: [[f64; 2 * BUTTER_ORDER + 1]; 12] = [
    [
        0.99308203517541,
        -1.98611621154089,
        -1.98616407035082,
        0.986211929160751,
        0.99308203517541,
    ],
    [
        0.992472550461293,
        -1.98488843762334,
        -1.98494510092258,
        0.979389350028798,
        0.992472550461293,
    ],
    [
        0.989641019334721,
        -1.97917472731008,
        -1.97928203866944,
        0.979389350028798,
        0.989641019334721,
    ],
    [
        0.98621192462708,
        -1.97223372919527,
        -1.97242384925416,
        0.97261396931306,
        0.98621192462708,
    ],
    [
        0.98500175787242,
        -1.96977855582618,
        -1.97000351574484,
        0.9702284756635,
        0.98500175787242,
    ],
    [
        0.97938932735214,
        -1.95835380975398,
        -1.95877865470428,
        0.95920349965459,
        0.97938932735214,
    ],
    [
        0.97531843204928,
        -1.95002759149878,
        -1.95063686409857,
        0.95124613669835,
        0.97531843204928,
    ],
    [
        0.97316523498161,
        -1.94561023566527,
        -1.94633046996323,
        0.94705070426118,
        0.97316523498161,
    ],
    [
        0.96454515552826,
        -1.92783286977036,
        -1.92909031105652,
        0.93034775234268,
        0.96454515552826,
    ],
    [
        0.96009142950541,
        -1.91858953033784,
        -1.92018285901082,
        0.92177618768381,
        0.96009142950541,
    ],
    [
        0.95856916599601,
        -1.9154210807478,
        -1.91713833199203,
        0.91885558323625,
        0.95856916599601,
    ],
    [
        0.94597685600279,
        -1.88903307939452,
        -1.89195371200558,
        0.89487434461664,
        0.94597685600279,
    ],
];

/// Filtro Yule de orden 10, con la misma secuencia de operaciones que el C.
fn filter_yule(
    input: &[f64],
    input_pos: usize,
    output: &mut [f64],
    output_pos: usize,
    samples: usize,
    kernel: &[f64; 2 * YULE_ORDER + 1],
) {
    for i in 0..samples {
        let ip = input_pos + i;
        let op = output_pos + i;
        let mut value = 1e-10;
        value += input[ip] * kernel[0];
        value -= output[op - 1] * kernel[1];
        value += input[ip - 1] * kernel[2];
        value -= output[op - 2] * kernel[3];
        value += input[ip - 2] * kernel[4];
        value -= output[op - 3] * kernel[5];
        value += input[ip - 3] * kernel[6];
        value -= output[op - 4] * kernel[7];
        value += input[ip - 4] * kernel[8];
        value -= output[op - 5] * kernel[9];
        value += input[ip - 5] * kernel[10];
        value -= output[op - 6] * kernel[11];
        value += input[ip - 6] * kernel[12];
        value -= output[op - 7] * kernel[13];
        value += input[ip - 7] * kernel[14];
        value -= output[op - 8] * kernel[15];
        value += input[ip - 8] * kernel[16];
        value -= output[op - 9] * kernel[17];
        value += input[ip - 9] * kernel[18];
        value -= output[op - 10] * kernel[19];
        value += input[ip - 10] * kernel[20];
        output[op] = value;
    }
}

/// Filtro Butterworth de orden 2, con la misma secuencia de operaciones que el C.
fn filter_butter(
    input: &[f64],
    input_pos: usize,
    output: &mut [f64],
    output_pos: usize,
    samples: usize,
    kernel: &[f64; 2 * BUTTER_ORDER + 1],
) {
    for i in 0..samples {
        let ip = input_pos + i;
        let op = output_pos + i;
        let mut value = input[ip] * kernel[0];
        value -= output[op - 1] * kernel[1];
        value += input[ip - 1] * kernel[2];
        value -= output[op - 2] * kernel[3];
        value += input[ip - 2] * kernel[4];
        output[op] = value;
    }
}

/// Suma los cuadrados de un bloque de 16 muestras en el mismo orden que el C.
fn sum_squares_block(samples: &[f64]) -> f64 {
    let mut acc = samples[0] * samples[0];
    for &sample in &samples[1..16] {
        acc += sample * sample;
    }
    acc
}

/// Analizador ReplayGain clásico con estado de pista y álbum.
pub struct GainAnalyzer {
    linpre: [f64; PREBUF_LEN],
    rinpre: [f64; PREBUF_LEN],
    lstep: Vec<f64>,
    rstep: Vec<f64>,
    lout: Vec<f64>,
    rout: Vec<f64>,
    sample_window: usize,
    totsamp: usize,
    lsum: f64,
    rsum: f64,
    freq_index: usize,
    hist_a: [u32; HIST_SIZE],
    hist_b: [u32; HIST_SIZE],
}

impl GainAnalyzer {
    /// Crea un analizador para la frecuencia de muestreo indicada.
    ///
    /// # Errors
    /// Devuelve [`Error::UnsupportedFormat`] si la frecuencia no es una de las
    /// doce admitidas por el algoritmo clásico.
    pub fn new(sample_rate: u32) -> Result<Self> {
        let freq_index = frequency_index(sample_rate).ok_or_else(|| {
            Error::UnsupportedFormat(format!(
                "frecuencia de muestreo no soportada por ReplayGain: {sample_rate} Hz"
            ))
        })?;
        let mut analyzer = Self {
            linpre: [0.0; PREBUF_LEN],
            rinpre: [0.0; PREBUF_LEN],
            lstep: vec![0.0; WORK_LEN],
            rstep: vec![0.0; WORK_LEN],
            lout: vec![0.0; WORK_LEN],
            rout: vec![0.0; WORK_LEN],
            sample_window: 0,
            totsamp: 0,
            lsum: 0.0,
            rsum: 0.0,
            freq_index,
            hist_a: [0; HIST_SIZE],
            hist_b: [0; HIST_SIZE],
        };
        analyzer.sample_window = (f64::from(sample_rate) * 50.0 / 1000.0).ceil() as usize;
        Ok(analyzer)
    }

    /// Reinicia el estado de pista para una nueva frecuencia de muestreo.
    ///
    /// Como en [`ResetSampleFrequency()`](../../../legacy/mp3gain/gain_analysis.c), el
    /// histograma acumulado de álbum (`B`) no se borra.
    ///
    /// # Errors
    /// Devuelve [`Error::UnsupportedFormat`] si la frecuencia no está soportada.
    pub fn reset_sample_frequency(&mut self, sample_rate: u32) -> Result<()> {
        let freq_index = frequency_index(sample_rate).ok_or_else(|| {
            Error::UnsupportedFormat(format!(
                "frecuencia de muestreo no soportada por ReplayGain: {sample_rate} Hz"
            ))
        })?;
        self.freq_index = freq_index;
        self.sample_window = (f64::from(sample_rate) * 50.0 / 1000.0).ceil() as usize;
        self.reset_track_state();
        self.hist_a.fill(0);
        Ok(())
    }

    /// Reinicia los filtros y contadores de la pista actual.
    fn reset_track_state(&mut self) {
        for i in 0..MAX_ORDER {
            self.linpre[i] = 0.0;
            self.rinpre[i] = 0.0;
            self.lstep[i] = 0.0;
            self.rstep[i] = 0.0;
            self.lout[i] = 0.0;
            self.rout[i] = 0.0;
        }
        self.totsamp = 0;
        self.lsum = 0.0;
        self.rsum = 0.0;
    }

    /// Analiza muestras mono en la escala PCM de 16 bits usada por el legado
    /// (muestras en `-32768.0..=32768.0`, no normalizadas a `-1.0..=1.0`).
    ///
    /// El decodificador de MP3 convierte la salida `f32` normalizada del
    /// decodificador multiplicando por 32768 antes de llamar a este método.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si el tamaño de bloque deja el estado
    /// interno en una condición inconsistente.
    pub fn analyze_mono(&mut self, samples: &[f64]) -> Result<()> {
        self.analyze_inner(samples, samples, 1)
    }

    /// Analiza muestras estéreo en la escala PCM de 16 bits usada por el legado.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si las longitudes no coinciden o si el
    /// estado interno queda inconsistente.
    pub fn analyze_stereo(&mut self, left: &[f64], right: &[f64]) -> Result<()> {
        if left.len() != right.len() {
            return Err(Error::InvalidInput(format!(
                "longitudes distintas para izquierda ({}) y derecha ({})",
                left.len(),
                right.len()
            )));
        }
        self.analyze_inner(left, right, 2)
    }

    #[allow(clippy::too_many_lines)]
    fn analyze_inner(&mut self, left: &[f64], right: &[f64], channels: u8) -> Result<()> {
        let num_samples = left.len();
        if num_samples == 0 {
            return Ok(());
        }
        if channels == 1 && left.len() != right.len() {
            return Err(Error::InvalidInput(
                "las muestras mono deben usar el mismo buffer".to_string(),
            ));
        }

        let copy_len = num_samples.min(MAX_ORDER);
        self.linpre[MAX_ORDER..MAX_ORDER + copy_len].copy_from_slice(&left[..copy_len]);
        self.rinpre[MAX_ORDER..MAX_ORDER + copy_len].copy_from_slice(&right[..copy_len]);

        let mut cursamplepos = 0usize;
        let mut batchsamples = num_samples;
        while batchsamples > 0 {
            let remaining_window = self.sample_window - self.totsamp;
            let mut cursamples = batchsamples.min(remaining_window);
            let (from_linpre, base) = if cursamplepos < MAX_ORDER {
                let max_chunk = MAX_ORDER - cursamplepos;
                if cursamples > max_chunk {
                    cursamples = max_chunk;
                }
                (true, MAX_ORDER + cursamplepos)
            } else {
                (false, cursamplepos)
            };

            let yule_kernel = &AB_YULE[self.freq_index];
            let output_pos = MAX_ORDER + self.totsamp;
            if from_linpre {
                filter_yule(
                    &self.linpre,
                    base,
                    &mut self.lstep,
                    output_pos,
                    cursamples,
                    yule_kernel,
                );
                filter_yule(
                    &self.rinpre,
                    base,
                    &mut self.rstep,
                    output_pos,
                    cursamples,
                    yule_kernel,
                );
            } else {
                filter_yule(
                    left,
                    base,
                    &mut self.lstep,
                    output_pos,
                    cursamples,
                    yule_kernel,
                );
                filter_yule(
                    right,
                    base,
                    &mut self.rstep,
                    output_pos,
                    cursamples,
                    yule_kernel,
                );
            }

            let butter_kernel = &AB_BUTTER[self.freq_index];
            filter_butter(
                &self.lstep,
                output_pos,
                &mut self.lout,
                output_pos,
                cursamples,
                butter_kernel,
            );
            filter_butter(
                &self.rstep,
                output_pos,
                &mut self.rout,
                output_pos,
                cursamples,
                butter_kernel,
            );

            let left_samples = &self.lout[output_pos..output_pos + cursamples];
            let right_samples = &self.rout[output_pos..output_pos + cursamples];
            let remainder = cursamples % 16;
            for &sample in &left_samples[..remainder] {
                self.lsum += sample * sample;
            }
            for &sample in &right_samples[..remainder] {
                self.rsum += sample * sample;
            }
            let blocks = cursamples / 16;
            let mut index = remainder;
            for _ in 0..blocks {
                self.lsum += sum_squares_block(&left_samples[index..index + 16]);
                self.rsum += sum_squares_block(&right_samples[index..index + 16]);
                index += 16;
            }

            batchsamples -= cursamples;
            cursamplepos += cursamples;
            self.totsamp += cursamples;

            if self.totsamp == self.sample_window {
                let rms = (self.lsum + self.rsum) / (self.totsamp as f64) * 0.5 + 1.0e-37;
                let value = (STEPS_PER_DB as f64) * 10.0 * rms.log10();
                let mut bucket = value as i32;
                if bucket < 0 {
                    bucket = 0;
                }
                if bucket >= HIST_SIZE as i32 {
                    bucket = HIST_SIZE as i32 - 1;
                }
                let bucket = bucket as usize;
                self.hist_a[bucket] = self.hist_a[bucket].wrapping_add(1);
                self.lsum = 0.0;
                self.rsum = 0.0;
                let window = self.sample_window;
                self.lout.copy_within(window..window + MAX_ORDER, 0);
                self.rout.copy_within(window..window + MAX_ORDER, 0);
                self.lstep.copy_within(window..window + MAX_ORDER, 0);
                self.rstep.copy_within(window..window + MAX_ORDER, 0);
                self.totsamp = 0;
            }
            if self.totsamp > self.sample_window {
                return Err(Error::InvalidInput(
                    "estado interno de ventana RMS inconsistente".to_string(),
                ));
            }
        }

        if num_samples < MAX_ORDER {
            let n = num_samples;
            self.linpre.copy_within(n..MAX_ORDER, 0);
            self.rinpre.copy_within(n..MAX_ORDER, 0);
            self.linpre[MAX_ORDER - n..MAX_ORDER].copy_from_slice(&left[..n]);
            self.rinpre[MAX_ORDER - n..MAX_ORDER].copy_from_slice(&right[..n]);
        } else {
            self.linpre[..MAX_ORDER].copy_from_slice(&left[num_samples - MAX_ORDER..]);
            self.rinpre[..MAX_ORDER].copy_from_slice(&right[num_samples - MAX_ORDER..]);
        }
        Ok(())
    }

    /// Devuelve la ganancia de la pista analizada y acumula su histograma en el
    /// del álbum, reiniciando el estado de pista.
    ///
    /// # Errors
    /// Devuelve [`Error::NotEnoughSamples`] si no se completó ninguna ventana;
    /// el estado de pista se reinicia igualmente, como en el legado.
    pub fn title_gain(&mut self) -> Result<f64> {
        let result = analyze_result(&self.hist_a);
        for (album, track) in self.hist_b.iter_mut().zip(self.hist_a.iter_mut()) {
            *album = album.wrapping_add(*track);
            *track = 0;
        }
        self.reset_track_state();
        if result == GAIN_NOT_ENOUGH_SAMPLES {
            Err(Error::NotEnoughSamples)
        } else {
            Ok(result)
        }
    }

    /// Calcula la ganancia de la pista analizada, extrae su histograma y
    /// reinicia el estado de pista sin tocar el histograma de álbum interno.
    ///
    /// A diferencia de [`GainAnalyzer::title_gain()`], no acumula el histograma
    /// en el álbum del analizador. Permite analizar cada pista con un
    /// [`GainAnalyzer`] independiente y fusionar después los histogramas con
    /// [`GainHistogram::merge()`] en el orden original, obteniendo el mismo
    /// resultado que la acumulación secuencial.
    ///
    /// El estado de pista se reinicia igualmente cuando no hay muestras
    /// suficientes, como en [`GainAnalyzer::title_gain()`].
    ///
    /// # Errors
    /// Devuelve [`Error::NotEnoughSamples`] en el resultado si no se completó
    /// ninguna ventana; el histograma devuelto queda vacío en ese caso.
    pub fn take_track_gain(&mut self) -> (Result<f64>, GainHistogram) {
        let result = analyze_result(&self.hist_a);
        let histogram = GainHistogram {
            bins: self.hist_a.to_vec(),
        };
        self.hist_a.fill(0);
        self.reset_track_state();
        let result = if result == GAIN_NOT_ENOUGH_SAMPLES {
            Err(Error::NotEnoughSamples)
        } else {
            Ok(result)
        };
        (result, histogram)
    }

    /// Devuelve la ganancia acumulada del álbum.
    ///
    /// # Errors
    /// Devuelve [`Error::NotEnoughSamples`] si el histograma de álbum está vacío.
    pub fn album_gain(&self) -> Result<f64> {
        let result = analyze_result(&self.hist_b);
        if result == GAIN_NOT_ENOUGH_SAMPLES {
            Err(Error::NotEnoughSamples)
        } else {
            Ok(result)
        }
    }
}

/// Histograma de ventanas RMS del análisis ReplayGain clásico.
///
/// Los bins cubren `MAX_DB` dB en pasos de `STEPS_PER_DB` centésimas de dB,
/// igual que en el código legado. La acumulación del histograma de álbum es
/// una suma `u32` con envolvimiento, por lo que fusionar histogramas de pista
/// en cualquier orden produce exactamente el mismo resultado.
#[derive(Clone, PartialEq, Eq)]
pub struct GainHistogram {
    bins: Vec<u32>,
}

impl Default for GainHistogram {
    fn default() -> Self {
        Self::empty()
    }
}

impl fmt::Debug for GainHistogram {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GainHistogram")
            .field("elements", &self.elements())
            .finish()
    }
}

impl GainHistogram {
    /// Crea un histograma vacío.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            bins: vec![0; HIST_SIZE],
        }
    }

    /// `true` si no tiene ninguna ventana acumulada.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bins.iter().all(|&count| count == 0)
    }

    /// Número total de ventanas acumuladas (con envolvimiento `u32`).
    #[must_use]
    pub fn elements(&self) -> u32 {
        self.bins
            .iter()
            .fold(0u32, |total, &count| total.wrapping_add(count))
    }

    /// Suma las ventanas de `other` en este histograma.
    ///
    /// La suma usa envolvimiento de `u32`, igual que la acumulación de álbum
    /// del código legado.
    pub fn merge(&mut self, other: &Self) {
        for (slot, &count) in self.bins.iter_mut().zip(other.bins.iter()) {
            *slot = slot.wrapping_add(count);
        }
    }

    /// Calcula la ganancia recomendada para este histograma.
    ///
    /// # Errors
    /// Devuelve [`Error::NotEnoughSamples`] si el histograma está vacío.
    pub fn recommended_gain(&self) -> Result<f64> {
        let result = analyze_result(&self.bins);
        if result == GAIN_NOT_ENOUGH_SAMPLES {
            Err(Error::NotEnoughSamples)
        } else {
            Ok(result)
        }
    }
}

/// Calcula la ganancia recomendada a partir de un histograma, como `analyzeResult`.
fn analyze_result(histogram: &[u32]) -> f64 {
    let mut elements = 0u32;
    for &count in histogram {
        elements = elements.wrapping_add(count);
    }
    if elements == 0 {
        return GAIN_NOT_ENOUGH_SAMPLES;
    }
    let mut upper = ((f64::from(elements) * (1.0 - RMS_PERCENTILE)).ceil()) as i64;
    let mut index = HIST_SIZE;
    loop {
        if index == 0 {
            break;
        }
        index -= 1;
        upper -= i64::from(histogram[index]);
        if upper <= 0 {
            break;
        }
    }
    PINK_REF - (index as f64) / (STEPS_PER_DB as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATES: [u32; 12] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000,
    ];

    #[test]
    fn accepts_all_classic_sample_rates() {
        for rate in SAMPLE_RATES {
            let analyzer = GainAnalyzer::new(rate);
            assert!(analyzer.is_ok(), "rate {rate}");
        }
        assert!(GainAnalyzer::new(12345).is_err());
    }

    #[test]
    fn silence_gives_pink_ref_gain() {
        let mut analyzer = GainAnalyzer::new(44_100).expect("analyzer");
        let samples = vec![0.0; 44_100];
        analyzer.analyze_mono(&samples).expect("analyze");
        let gain = analyzer.title_gain().expect("gain");
        assert!((gain - PINK_REF).abs() < 1e-9, "gain {gain}");
    }

    #[test]
    fn short_input_reports_not_enough_samples_and_resets() {
        let mut analyzer = GainAnalyzer::new(44_100).expect("analyzer");
        let samples = vec![0.1; 100];
        analyzer.analyze_mono(&samples).expect("analyze");
        assert!(matches!(
            analyzer.title_gain(),
            Err(Error::NotEnoughSamples)
        ));
        // El estado de pista se reinició: otra muestra corta no acumula con la anterior.
        assert!(matches!(
            analyzer.title_gain(),
            Err(Error::NotEnoughSamples)
        ));
    }

    #[test]
    fn sine_wave_has_finite_gain_and_album_accumulates() {
        let sample_rate = 44_100u32;
        let mut analyzer = GainAnalyzer::new(sample_rate).expect("analyzer");
        let samples: Vec<f64> = (0..sample_rate)
            .map(|i| {
                let t = f64::from(i) / f64::from(sample_rate);
                (2.0 * std::f64::consts::PI * 1000.0 * t).sin() * 0.1 * 32_768.0
            })
            .collect();
        analyzer.analyze_mono(&samples).expect("analyze");
        let track = analyzer.title_gain().expect("track");
        assert!(track.is_finite());
        assert!(track > -15.0 && track < 15.0, "track {track}");
        let album = analyzer.album_gain().expect("album");
        assert!(
            (album - track).abs() < 0.001,
            "album {album}, track {track}"
        );
    }

    #[test]
    fn reset_keeps_album_histogram() {
        let mut analyzer = GainAnalyzer::new(44_100).expect("analyzer");
        analyzer.analyze_mono(&vec![0.0; 44_100]).expect("analyze");
        let track = analyzer.title_gain().expect("track");
        let album_before = analyzer.album_gain().expect("album");
        analyzer.reset_sample_frequency(48_000).expect("reset");
        let album_after = analyzer.album_gain().expect("album after reset");
        assert!((album_before - album_after).abs() < 1e-12);
        assert!((album_before - track).abs() < 1e-12);
    }

    #[test]
    fn merged_track_histograms_match_shared_album_analyzer() {
        let sample_rate = 44_100u32;
        let first: Vec<f64> = (0..sample_rate)
            .map(|i| {
                let t = f64::from(i) / f64::from(sample_rate);
                (2.0 * std::f64::consts::PI * 440.0 * t).sin() * 0.2 * 32_768.0
            })
            .collect();
        let second: Vec<f64> = (0..sample_rate)
            .map(|i| {
                let t = f64::from(i) / f64::from(sample_rate);
                (2.0 * std::f64::consts::PI * 1_000.0 * t).sin() * 0.05 * 32_768.0
            })
            .collect();

        let mut shared = GainAnalyzer::new(sample_rate).expect("shared");
        shared.analyze_mono(&first).expect("first shared");
        let first_gain = shared.title_gain().expect("first gain");
        shared.analyze_mono(&second).expect("second shared");
        let second_gain = shared.title_gain().expect("second gain");
        let shared_album = shared.album_gain().expect("shared album");

        let mut first_analyzer = GainAnalyzer::new(sample_rate).expect("first analyzer");
        first_analyzer.analyze_mono(&first).expect("first isolated");
        let (isolated_first_gain, first_histogram) = first_analyzer.take_track_gain();
        let isolated_first_gain = isolated_first_gain.expect("isolated first gain");
        let mut second_analyzer = GainAnalyzer::new(sample_rate).expect("second analyzer");
        second_analyzer
            .analyze_mono(&second)
            .expect("second isolated");
        let (isolated_second_gain, second_histogram) = second_analyzer.take_track_gain();
        let isolated_second_gain = isolated_second_gain.expect("isolated second gain");

        assert_eq!(isolated_first_gain, first_gain);
        assert_eq!(isolated_second_gain, second_gain);
        assert!(!first_histogram.is_empty());
        assert!(!second_histogram.is_empty());
        assert!(first_histogram.elements() > 0);
        let mut merged = GainHistogram::empty();
        merged.merge(&first_histogram);
        merged.merge(&second_histogram);
        assert_eq!(
            merged.recommended_gain().expect("merged album"),
            shared_album
        );

        let empty = GainHistogram::empty();
        assert!(empty.is_empty());
        assert!(matches!(
            empty.recommended_gain(),
            Err(Error::NotEnoughSamples)
        ));
    }

    #[test]
    fn take_track_gain_reports_not_enough_samples_and_resets() {
        let mut analyzer = GainAnalyzer::new(44_100).expect("analyzer");
        analyzer.analyze_mono(&vec![0.1; 100]).expect("analyze");
        let (result, histogram) = analyzer.take_track_gain();
        assert!(matches!(result, Err(Error::NotEnoughSamples)));
        assert!(histogram.is_empty());
        let (second, _) = analyzer.take_track_gain();
        assert!(matches!(second, Err(Error::NotEnoughSamples)));
    }

    #[test]
    fn stereo_and_chunked_analysis_are_equivalent() {
        let sample_rate = 44_100u32;
        let left: Vec<f64> = (0..sample_rate)
            .map(|i| (f64::from(i) * 0.01).sin() * 0.2 * 32_768.0)
            .collect();
        let right: Vec<f64> = (0..sample_rate)
            .map(|i| (f64::from(i) * 0.02).cos() * 0.15 * 32_768.0)
            .collect();

        let mut full = GainAnalyzer::new(sample_rate).expect("analyzer");
        full.analyze_stereo(&left, &right).expect("full");
        let full_gain = full.title_gain().expect("full gain");

        let mut chunked = GainAnalyzer::new(sample_rate).expect("analyzer");
        for (l_chunk, r_chunk) in left.chunks(333).zip(right.chunks(333)) {
            chunked.analyze_stereo(l_chunk, r_chunk).expect("chunk");
        }
        let chunked_gain = chunked.title_gain().expect("chunked gain");
        assert!(
            (full_gain - chunked_gain).abs() < 1e-9,
            "full {full_gain}, chunked {chunked_gain}"
        );
    }
}
