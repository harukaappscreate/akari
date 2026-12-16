// Time-of-day presets for the space. Colours are linear-ish targets that the
// world eases towards when the mood changes.
export const MOODS = {
  night: {
    label: '夜',
    skyTop: '#040713',
    skyHorizon: '#1a2445',
    water: '#050a16',
    hills: '#0a1024',
    stars: 1.0,
    haze: 0.55,
  },
  dusk: {
    label: '夕暮れ',
    skyTop: '#120f2a',
    skyHorizon: '#5e3848',
    water: '#0b0a1a',
    hills: '#140f22',
    stars: 0.35,
    haze: 0.75,
  },
  dawn: {
    label: '明け方',
    skyTop: '#16223f',
    skyHorizon: '#a98c8f',
    water: '#0d1426',
    hills: '#1b2236',
    stars: 0.12,
    haze: 0.9,
  },
  day: {
    label: '昼',
    skyTop: '#4f6f96',
    skyHorizon: '#b9c6d2',
    water: '#1a2a3d',
    hills: '#3a4a5e',
    stars: 0.0,
    haze: 1.0,
  },
};

export const LAMP_COLORS = ['#ffb760', '#ffd27a', '#ff8f6b', '#9fd3ff', '#b9f2c6', '#e3b8ff'];
