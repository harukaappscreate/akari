// Akari 3D desktop — entry point
// Copyright (c) 2026 haruka_apps — MIT License
import './styles.css';
import { AkariApp } from './app.js';

const app = new AkariApp();
window.akari = app;
app.start();
