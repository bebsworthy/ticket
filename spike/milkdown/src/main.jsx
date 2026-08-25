import React from 'react';
import { createRoot } from 'react-dom/client';
import App from './App.jsx';
import '@milkdown/theme-nord/style.css';
import './styles.css';

createRoot(document.getElementById('app')).render(<App />);
