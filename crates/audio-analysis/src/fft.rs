//! La FFT vive en el núcleo compartido (`douno-nucleos::audio`); aquí solo
//! se re-exporta para los consumidores internos históricos. Una sola
//! implementación Cooley-Tukey en todo el producto.
pub use douno_nucleos::audio::Fft;
